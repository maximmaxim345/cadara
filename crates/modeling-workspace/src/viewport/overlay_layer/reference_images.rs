use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use iced::wgpu::{self, util::DeviceExt};
use project::{Attachment, AttachmentId};
use std::sync::Arc;

use super::Vertex;
use crate::viewport::reference_images::{ImageDrawData, ImageQuad};

#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct ImageVertex {
    pos: glam::Vec3,
    uv: [f32; 2],
    opacity: f32,
}

impl ImageVertex {
    const ATTRIBS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x2,
        2 => Float32,
    ];

    const fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// Texture coordinates of the corners in texture order, the image's top row first in memory.
const CORNER_UVS: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// Draws reference images, decoding each image file once while an open document shows it.
#[derive(Debug)]
pub(super) struct ImageRenderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Matches the target's sRGB encoding, so texels reach the target unchanged.
    texture_format: wgpu::TextureFormat,
    /// Texture of each image file seen, `None` for one that does not decode.
    textures: HashMap<AttachmentId, Option<wgpu::BindGroup>>,
    quads: Option<wgpu::Buffer>,
    draws: Vec<(AttachmentId, Range<u32>)>,
    /// Outlines of images without a texture, a line list.
    pub(super) outlines: Option<(wgpu::Buffer, u32)>,
}

pub(super) const SHADER: &str = include_str!("image.wgsl");

impl ImageRenderer {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        camera_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reference image shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reference image layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("reference image pipeline layout"),
            bind_group_layouts: &[camera_layout, &layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("reference image"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_image"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[ImageVertex::desc()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_image"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            // Biased like face highlights, so an image on a face covers it.
            depth_stencil: Some(wgpu::DepthStencilState {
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
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("reference image sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let texture_format = if format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        Self {
            pipeline,
            layout,
            sampler,
            texture_format,
            textures: HashMap::new(),
            quads: None,
            draws: Vec::new(),
            outlines: None,
        }
    }

    /// Uploads new textures, `picked` among them, drops those neither drawn nor `retained`.
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &ImageDrawData,
        picked: Option<&Arc<Attachment>>,
        retained: &BTreeSet<AttachmentId>,
    ) {
        self.textures.retain(|id, _| {
            retained.contains(id) || data.images.iter().any(|quad| quad.image == *id)
        });
        for quad in &data.images {
            if self.textures.contains_key(&quad.image) {
                continue;
            }
            let bytes = quad.file.as_ref().map(|file| &**file.0).or_else(|| {
                picked
                    .filter(|picked| picked.id() == quad.image)
                    .map(|picked| &***picked)
            });
            let Some(bytes) = bytes else {
                continue;
            };
            let texture = self.upload(device, queue, bytes);
            self.textures.insert(quad.image, texture);
        }
        let mut vertices: Vec<ImageVertex> = Vec::new();
        let mut outline: Vec<Vertex> = Vec::new();
        self.draws.clear();
        for quad in &data.images {
            if matches!(self.textures.get(&quad.image), Some(Some(_))) {
                let start = vertices.len();
                vertices.extend(quad_vertices(quad));
                #[allow(clippy::cast_possible_truncation, reason = "a few vertices per image")]
                self.draws
                    .push((quad.image, start as u32..vertices.len() as u32));
            } else {
                for i in 0..4 {
                    outline.push(Vertex {
                        pos: quad.corners[i],
                    });
                    outline.push(Vertex {
                        pos: quad.corners[(i + 1) % 4],
                    });
                }
            }
        }
        self.quads = (!vertices.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("reference image quads"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        #[allow(clippy::cast_possible_truncation, reason = "eight vertices per image")]
        let outline_count = outline.len() as u32;
        self.outlines = (!outline.is_empty()).then(|| {
            (
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("reference image outlines"),
                    contents: bytemuck::cast_slice(&outline),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                outline_count,
            )
        });
    }

    /// The bind group of the decoded `bytes`, `None` when they are no readable image.
    fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bytes: &[u8],
    ) -> Option<wgpu::BindGroup> {
        let levels = match mip_levels(bytes, device.limits().max_texture_dimension_2d) {
            Ok(levels) => levels,
            Err(e) => {
                log::error!("a reference image does not decode: {e}");
                return None;
            }
        };
        let (width, height) = levels[0].dimensions();
        #[allow(clippy::cast_possible_truncation, reason = "at most 32 levels")]
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reference image"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.texture_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, pixels) in (0u32..).zip(&levels) {
            let (w, h) = pixels.dimensions();
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                pixels.as_raw(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("reference image"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        }))
    }

    /// Draws the images with a texture, binding `camera` as group 0.
    pub(super) fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>, camera: &wgpu::BindGroup) {
        let Some(quads) = &self.quads else {
            return;
        };
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, camera, &[]);
        render_pass.set_vertex_buffer(0, quads.slice(..));
        for (image, range) in &self.draws {
            if let Some(Some(texture)) = self.textures.get(image) {
                render_pass.set_bind_group(1, texture, &[]);
                render_pass.draw(range.clone(), 0..1);
            }
        }
    }
}

fn quad_vertices(quad: &ImageQuad) -> impl Iterator<Item = ImageVertex> + '_ {
    [0, 1, 2, 0, 2, 3].into_iter().map(|i| ImageVertex {
        pos: quad.corners[i],
        uv: CORNER_UVS[i],
        opacity: quad.opacity,
    })
}

/// The decoded image no larger than `max_size` across, then each half as large down to one pixel.
fn mip_levels(bytes: &[u8], max_size: u32) -> Result<Vec<image::RgbaImage>, image::ImageError> {
    use image::imageops::{resize, FilterType};
    let mut base = image::load_from_memory(bytes)?.into_rgba8();
    let (w, h) = base.dimensions();
    if w.max(h) > max_size {
        let scale = f64::from(max_size) / f64::from(w.max(h));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "scaled down within the limit"
        )]
        let size = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
        base = resize(&base, size(w), size(h), FilterType::Triangle);
    }
    let mut levels = vec![base];
    loop {
        let (w, h) = levels
            .last()
            .expect("starts with the base level")
            .dimensions();
        if w == 1 && h == 1 {
            return Ok(levels);
        }
        let next = resize(
            levels.last().expect("starts with the base level"),
            (w / 2).max(1),
            (h / 2).max(1),
            FilterType::Triangle,
        );
        levels.push(next);
    }
}
