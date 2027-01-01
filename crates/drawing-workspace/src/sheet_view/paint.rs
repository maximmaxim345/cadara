//! Draws the sheet: every line is one quad on the graphics card, and moving a view, the sheet or
//! the eye only writes where its strokes start.

mod raster;

use super::{Place, SheetState, Tool};
use crate::lines::Picture;
use iced::wgpu::{self, util::DeviceExt};
use iced::widget::shader;
use model_io::dimension::Trust;
use model_io::page::{Pen, CHAIN, DASHES};
use std::sync::Arc;
use uuid::Uuid;
use viewport::ErasedPrimitive;

/// Pixels between a view and its frame.
pub const FRAME_GAP: f32 = 6.0;
/// Pixels between a parts list and its frame.
const LIST_GAP: f32 = 3.0;
/// Pixels of the lines pointed out for a dimension.
const MARKED: f32 = 3.0;
/// How far, in millimeters of paper, a chord may lie from the curve it stands for.
const CHORD: f64 = 0.02;

const INK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const PAPER: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Hidden lines, lighter than the others since their dashes run together from afar.
const HIDDEN_INK: [f32; 4] = [0.45, 0.45, 0.45, 1.0];

pub(super) const SHADER: &str = include_str!("sheet.wgsl");

#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Stroke {
    a: [f32; 2],
    b: [f32; 2],
    color: [f32; 4],
    /// Millimeters of paper, or pixels below zero.
    width: f32,
    /// 1 ends square, 0 round.
    square: f32,
    /// Millimeters of paper from where the dashes last started over to `a`, below zero for a solid
    /// line.
    run: f32,
    /// 1 for a chain line, 0 for a dashed one.
    chain: f32,
}

impl Stroke {
    const ATTRIBS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x2,
        2 => Float32x4,
        3 => Float32,
        4 => Float32,
        5 => Float32,
        6 => Float32,
    ];

    const fn line([a, b]: [[f32; 2]; 2], width: f32, color: [f32; 4]) -> Self {
        Self {
            a,
            b,
            color,
            width,
            square: 0.0,
            run: -1.0,
            chain: 0.0,
        }
    }

    /// The rectangle from `low` to `high`, filled.
    const fn filled(low: [f32; 2], high: [f32; 2], color: [f32; 4]) -> Self {
        let middle = f32::midpoint(low[1], high[1]);
        Self {
            a: [low[0], middle],
            b: [high[0], middle],
            color,
            width: high[1] - low[1],
            square: 1.0,
            run: -1.0,
            chain: 0.0,
        }
    }

    /// The outline of the rectangle from `low` to `high`.
    fn outline(low: [f32; 2], high: [f32; 2], width: f32, color: [f32; 4]) -> [Self; 4] {
        let corners = [low, [high[0], low[1]], high, [low[0], high[1]]];
        std::array::from_fn(|i| Self::line([corners[i], corners[(i + 1) % 4]], width, color))
    }
}

#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Layer {
    origin: [f32; 2],
    viewport: [f32; 2],
    paper: f32,
    screen: f32,
    /// What the shader leaves out before its four numbers in a row.
    gap: [f32; 2],
    /// Millimeters of paper of two dashes of a hidden line, each with the space after it.
    dashes: [f32; 4],
    /// Those of a chain line.
    chain: [f32; 4],
}

/// Bytes of what the shader reads of a layer.
pub const LAYER_SIZE: usize = size_of::<Layer>();

/// The strokes of one layer.
#[derive(Debug)]
enum Strokes {
    /// The empty paper, the frames around views, the lines of sections and the dimensions, made for
    /// one frame.
    Made(Vec<Stroke>),
    /// The lines of a view, or the border and the title block, kept on the graphics card while
    /// they show.
    Kept(Arc<Picture>),
}

/// The sheet as it looks in one frame.
#[derive(Debug)]
pub(super) struct SheetPrimitive {
    /// Each with where its zero shows in logical pixels.
    layers: Vec<(iced::Point, Strokes)>,
    /// Logical pixels of a millimeter of paper.
    zoom: f32,
    /// Width and height of the paper, which its pens go by.
    paper: [f64; 2],
}

#[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
const fn single(place: Place) -> [f32; 2] {
    [place[0] as f32, place[1] as f32]
}

impl SheetPrimitive {
    pub(super) fn of(state: &SheetState) -> Self {
        let sheet = &state.sheet;
        let size = single(sheet.size);
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let zoom = state.looking().zoom as f32;
        let mut layers = Vec::new();
        if size[0] > 0.0 {
            let edge = color(icara::theme::OUTLINE);
            let mut paper = vec![Stroke::filled([0.0; 2], size, PAPER)];
            paper.extend(Stroke::outline([0.0; 2], size, -1.0, edge));
            let corner = state.on_screen([0.0; 2]);
            layers.push((corner, Strokes::Made(paper)));
            if let Some(frame) = &sheet.frame.0 {
                layers.push((corner, Strokes::Kept(Arc::clone(frame))));
            }
        }
        for view in &sheet.views {
            let origin = state.on_screen(state.place_of(view));
            if let Some(picture) = &view.picture.0 {
                layers.push((origin, Strokes::Kept(Arc::clone(picture))));
            }
            let selected = state.selected == Some(view.id);
            let frame = if view.failed {
                Some((
                    if selected { -3.0 } else { -1.5 },
                    icara::theme::FAILED_FRAME,
                ))
            } else if view.warns() && state.drag.is_none() {
                Some((
                    if selected { -3.0 } else { -1.5 },
                    icara::theme::WARNING_FRAME,
                ))
            } else if selected {
                Some((-2.0, icara::theme::ACCENT))
            } else if state.hovered == Some(view.id) || view.picture.0.is_none() {
                Some((-1.0, icara::theme::DIMMED_INK))
            } else {
                None
            };
            if let Some((width, ink)) = frame {
                let area = view.area();
                let [low, high] =
                    [(area.low, -FRAME_GAP), (area.high, FRAME_GAP)].map(|(at, gap)| {
                        single([at[0] - view.at[0], at[1] - view.at[1]]).map(|at| at + gap / zoom)
                    });
                let frame = Stroke::outline(low, high, width, color(ink));
                layers.push((origin, Strokes::Made(frame.to_vec())));
            }
            let marked = marked(state, view.id);
            if !marked.is_empty() {
                layers.push((origin, Strokes::Made(marked)));
            }
        }
        for (list, by) in state.lists() {
            let origin = state.on_screen(by);
            if let Some(picture) = &list.picture.0 {
                layers.push((origin, Strokes::Kept(Arc::clone(picture))));
            }
            let ink = if state.selected == Some(list.id) {
                Some((-2.0, icara::theme::ACCENT))
            } else {
                (state.hovered == Some(list.id)).then_some((-1.0, icara::theme::DIMMED_INK))
            };
            if let Some((width, ink)) = ink {
                let areas = list.table.areas.iter().flat_map(|area| {
                    let [low, high] = [(area.low, -LIST_GAP), (area.high, LIST_GAP)]
                        .map(|(at, gap)| single(at).map(|at| at + gap / zoom));
                    Stroke::outline(low, high, width, color(ink))
                });
                layers.push((origin, Strokes::Made(areas.collect())));
            }
        }
        for over in [cuts(state), dimensions(state), balloons(state)] {
            if !over.is_empty() {
                layers.push((state.on_screen([0.0; 2]), Strokes::Made(over)));
            }
        }
        Self {
            layers,
            zoom,
            paper: sheet.size,
        }
    }
}

/// The lines of the view `id` that are pointed out for a dimension.
fn marked(state: &SheetState, id: Uuid) -> Vec<Stroke> {
    let ink = color(icara::theme::ACCENT);
    let line = |ends| Stroke::line(ends, -MARKED, ink);
    let picked = state.marked.iter().filter(|(view, _)| *view == id);
    let picked = picked.flat_map(|(_, lines)| lines);
    let picked = picked.flat_map(|line| line.windows(2).map(|ends| [ends[0], ends[1]]));
    let mut strokes: Vec<_> = picked.map(|ends| line(ends.map(single))).collect();
    // A second line is picked in the view of the first.
    let own = (state.marked.as_ref()).is_none_or(|(view, _)| *view == id);
    let own = own && state.tool != Some(Tool::Part);
    if let Some((_, hovered)) = state.hovered_line.filter(|(view, _)| own && *view == id) {
        let views = state.sheet.views.iter().filter(|view| view.id == id);
        let shown = views.filter_map(|view| view.picture.0.as_ref());
        let shown = shown.flat_map(|picture| &picture.strokes);
        let hovered = shown.filter(|stroke| stroke.from == Some(hovered));
        strokes.extend(hovered.map(|stroke| line(stroke.ends)));
    }
    strokes
}

/// The lines sections cut the views along, whose letters and arrows [`crate::words`] draws.
fn cuts(state: &SheetState) -> Vec<Stroke> {
    let strokes = state.cuts().flat_map(|(section, mark)| {
        let ink = color(state.ink(section, Trust::Sure));
        mark.lines.into_iter().flat_map(move |line| {
            let [width, _] = single([line.pen.width(state.sheet.size), 0.0]);
            let points = line.curve.points(CHORD);
            let strokes = points.windows(2).map(|ends| {
                let stroke = Stroke::line([ends[0], ends[1]].map(single), width, ink);
                if line.pen.dashes().is_some() {
                    Stroke {
                        run: 0.0,
                        chain: 1.0,
                        ..stroke
                    }
                } else {
                    stroke
                }
            });
            strokes.collect::<Vec<_>>()
        })
    });
    strokes.collect()
}

/// The circles around the numbers of the parts lists with their lines, whose arrows and numbers
/// [`crate::words`] draws.
fn balloons(state: &SheetState) -> Vec<Stroke> {
    let [width, _] = single([Pen::Dimension.width(state.sheet.size), 0.0]);
    let strokes = state.balloons().flat_map(|(placed, middle)| {
        let ink = color(state.ink(placed.id, Trust::Sure));
        let (lines, ..) = placed.balloon.drawn(middle);
        let lines = lines.into_iter().flat_map(move |line| {
            let points = line.points(CHORD);
            let ends = points.windows(2).map(|ends| [ends[0], ends[1]].map(single));
            ends.map(|ends| Stroke::line(ends, width, ink))
                .collect::<Vec<_>>()
        });
        lines.collect::<Vec<_>>()
    });
    strokes.collect()
}

/// The lines of the dimensions, whose numbers and arrows [`crate::words`] draws.
fn dimensions(state: &SheetState) -> Vec<Stroke> {
    let [width, _] = single([Pen::Dimension.width(state.sheet.size), 0.0]);
    let strokes = state.marks().flat_map(|(dimension, mark)| {
        let ink = color(state.ink(dimension.id, dimension.measured.trust));
        let selected = state.selected == Some(dimension.id);
        let width = if selected { -2.0 } else { width };
        let points = mark.lines.into_iter().map(|line| line.points(CHORD));
        let ends = points.flat_map(|points| {
            let ends = points.windows(2).map(|ends| [ends[0], ends[1]]);
            ends.collect::<Vec<_>>()
        });
        let strokes = ends.map(move |ends| Stroke::line(ends.map(single), width, ink));
        strokes.collect::<Vec<_>>()
    });
    strokes.collect()
}

/// `color` as the overlays of the other views hand it to their shaders.
const fn color(color: iced::Color) -> [f32; 4] {
    [color.r, color.g, color.b, color.a]
}

impl ErasedPrimitive for SheetPrimitive {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        storage: &mut shader::Storage,
        bounds: &iced::Rectangle,
        viewport: &shader::Viewport,
    ) {
        if !storage.has::<SheetPainter>() {
            storage.store::<SheetPainter, _>(SheetPainter::new(device, format));
        }
        let painter = storage
            .get_mut::<SheetPainter>()
            .expect("stored above")
            .downcast_mut::<SheetPainter>()
            .expect("stored under its own type");
        painter.update(device, queue, self, bounds.size(), viewport.scale_factor());
    }

    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        storage: &shader::Storage,
        target: &wgpu::TextureView,
        clip_bounds: &iced::Rectangle<u32>,
    ) {
        let painter = storage
            .get::<SheetPainter>()
            .expect("stored in prepare")
            .downcast_ref::<SheetPainter>()
            .expect("stored under its own type");
        painter.draw(encoder, target, *clip_bounds);
    }
}

/// The pipeline and what it draws in this frame.
#[derive(Debug)]
struct SheetPainter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// Bytes from one layer to the next.
    stride: u32,
    /// The [`Layer`] of every draw and how many it has room for.
    layers: Option<(wgpu::Buffer, wgpu::BindGroup, usize)>,
    kept: Vec<KeptPicture>,
    /// By layer.
    draws: Vec<Uploaded>,
}

/// Buffers with the strokes of a layer and how many each holds.
type Uploaded = Vec<(wgpu::Buffer, u32)>;

#[derive(Debug)]
struct KeptPicture {
    picture: Arc<Picture>,
    paper: [f64; 2],
    strokes: Uploaded,
}

// The app draws on one thread in a browser, where wgpu's types hold objects of its page.
#[cfg(target_arch = "wasm32")]
unsafe impl Send for SheetPainter {}

#[cfg(target_arch = "wasm32")]
unsafe impl Sync for SheetPainter {}

impl shader::Pipeline for SheetPainter {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self::new(device, format)
    }
}

impl SheetPainter {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sheet"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sheet layer"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(size_of::<Layer>() as u64),
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sheet"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sheet"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_stroke"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: size_of::<Stroke>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &Stroke::ATTRIBS,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_stroke"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let size = u32::try_from(size_of::<Layer>()).expect("a few numbers");
        Self {
            pipeline,
            layout,
            stride: size.next_multiple_of(device.limits().min_uniform_buffer_offset_alignment),
            layers: None,
            kept: Vec::new(),
            draws: Vec::new(),
        }
    }

    fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sheet: &SheetPrimitive,
        size: iced::Size,
        scale_factor: f32,
    ) {
        let shows = |kept: &KeptPicture| {
            kept.paper.map(f64::to_bits) == sheet.paper.map(f64::to_bits)
                && (sheet.layers.iter()).any(|(_, strokes)| {
                    matches!(strokes, Strokes::Kept(picture) if Arc::ptr_eq(picture, &kept.picture))
                })
        };
        self.kept.retain(shows);
        self.draws.clear();
        let [dash, space] = single(DASHES);
        let [[long, gap], [short, end]] = [[CHAIN[0], CHAIN[1]], [CHAIN[2], CHAIN[3]]].map(single);
        let mut layers = vec![0; self.stride as usize * sheet.layers.len()];
        for ((origin, strokes), layer) in
            (sheet.layers.iter()).zip(layers.chunks_exact_mut(self.stride as usize))
        {
            let placed = Layer {
                origin: [origin.x * scale_factor, origin.y * scale_factor],
                viewport: [
                    (size.width * scale_factor).max(1.0),
                    (size.height * scale_factor).max(1.0),
                ],
                paper: sheet.zoom * scale_factor,
                screen: scale_factor,
                gap: [0.0; 2],
                dashes: [dash, space, dash, space],
                chain: [long, gap, short, end],
            };
            layer[..size_of::<Layer>()].copy_from_slice(bytemuck::bytes_of(&placed));
            let draw = match strokes {
                Strokes::Made(strokes) => uploaded(device, strokes),
                Strokes::Kept(picture) => self.kept(device, picture, sheet.paper),
            };
            self.draws.push(draw);
        }
        if layers.is_empty() {
            return;
        }
        if (self.layers.as_ref()).is_none_or(|(.., room)| *room < layers.len()) {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sheet layers"),
                size: layers.len() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sheet layers"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(size_of::<Layer>() as u64),
                    }),
                }],
            });
            self.layers = Some((buffer, bind_group, layers.len()));
        }
        if let Some((buffer, ..)) = &self.layers {
            queue.write_buffer(buffer, 0, &layers);
        }
    }

    /// The lines of `picture` on the graphics card, sent there the first time.
    fn kept(&mut self, device: &wgpu::Device, picture: &Arc<Picture>, paper: [f64; 2]) -> Uploaded {
        if let Some(kept) = (self.kept.iter()).find(|k| Arc::ptr_eq(&k.picture, picture)) {
            return kept.strokes.clone();
        }
        let strokes: Vec<_> = strokes_of(picture, paper).collect();
        let strokes = uploaded(device, &strokes);
        self.kept.push(KeptPicture {
            picture: Arc::clone(picture),
            paper,
            strokes: strokes.clone(),
        });
        strokes
    }

    fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        view: iced::Rectangle<u32>,
    ) {
        let Some((_, layers, _)) = &self.layers else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sheet"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        #[expect(clippy::cast_precision_loss, reason = "pixels")]
        pass.set_viewport(
            view.x as f32,
            view.y as f32,
            view.width as f32,
            view.height as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(view.x, view.y, view.width, view.height);
        pass.set_pipeline(&self.pipeline);
        for (draws, offset) in self.draws.iter().zip((0..).step_by(self.stride as usize)) {
            pass.set_bind_group(0, layers, &[offset]);
            for (strokes, count) in draws {
                pass.set_vertex_buffer(0, strokes.slice(..));
                pass.draw(0..6, 0..*count);
            }
        }
    }
}

/// The lines of `picture` as the pens draw them on a sheet of `paper`.
fn strokes_of(picture: &Picture, paper: [f64; 2]) -> impl Iterator<Item = Stroke> + '_ {
    picture.strokes.iter().map(move |line| {
        let [width, _] = single([line.pen.width(paper), 0.0]);
        match line.pen {
            Pen::Hidden => Stroke {
                run: line.run,
                ..Stroke::line(line.ends, width, HIDDEN_INK)
            },
            Pen::Axis | Pen::Trail => Stroke {
                run: line.run,
                chain: 1.0,
                ..Stroke::line(line.ends, width, INK)
            },
            _ => Stroke::line(line.ends, width, INK),
        }
    })
}

/// `strokes` on the graphics card, in as many buffers as its limit asks for.
fn uploaded(device: &wgpu::Device, strokes: &[Stroke]) -> Uploaded {
    pieces(strokes, device.limits().max_buffer_size)
        .map(|piece| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sheet strokes"),
                contents: bytemuck::cast_slice(piece),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, u32::try_from(piece.len()).unwrap_or(u32::MAX))
        })
        .collect()
}

/// `items` in pieces that each fit a buffer of `limit` bytes, and none without any.
pub fn pieces<T>(items: &[T], limit: u64) -> std::slice::Chunks<'_, T> {
    let most = limit.min(u64::from(u32::MAX)) / size_of::<T>().max(1) as u64;
    items.chunks(usize::try_from(most).unwrap_or(usize::MAX).max(1))
}
