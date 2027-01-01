use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use iced::wgpu::{self, util::DeviceExt};
use project::{Attachment, AttachmentId};
use std::sync::Arc;

use super::Vertex;
use crate::viewport::appearance::refine;
use crate::viewport::outbox::UnreadImages;
use crate::viewport::reference_images::{ImageDrawData, ImageQuad};
pub use decode::decodable;
use decode::{Awaited, Decode, Levels};
#[cfg(not(target_arch = "wasm32"))]
pub use decode::{KeptImage, KeptImages};

mod decode;

#[cfg(debug_driver)]
pub use decode::decoding;
#[cfg(all(debug_driver, not(target_arch = "wasm32")))]
pub use decode::hold_decoding;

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

/// What is still to do for an image that is to show.
#[derive(Debug)]
enum Loading {
    Decode(Decode),
    Upload(Upload),
}

/// A decoded image that uploads over several frames, so none of them waits for all of it.
#[derive(Debug)]
struct Upload {
    texture: wgpu::Texture,
    levels: Levels,
    _awaited: Arc<Awaited>,
}

impl Upload {
    fn start(device: &wgpu::Device, format: wgpu::TextureFormat, levels: Levels) -> Self {
        let (width, height, mip_level_count) = levels.size;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reference image"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            texture,
            levels,
            _awaited: Awaited::start(),
        }
    }

    /// Uploads what one frame has the time for, `true` once the texture is complete.
    fn go_on(&mut self, queue: &wgpu::Queue) -> bool {
        for (part, pixels) in self.levels.next_parts() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: part.level,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: part.y,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * part.width),
                    rows_per_image: Some(part.rows),
                },
                wgpu::Extent3d {
                    width: part.width,
                    height: part.rows,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.levels.is_empty()
    }
}

/// Draws reference images, decoding each image file once while an open document shows it and its outline meanwhile.
#[derive(Debug)]
pub(super) struct ImageRenderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Matches the target's sRGB encoding, so texels reach the target unchanged.
    texture_format: wgpu::TextureFormat,
    /// Texture of each image file seen, or why it does not decode.
    textures: HashMap<AttachmentId, Result<wgpu::BindGroup, Arc<str>>>,
    /// The file that decodes or uploads, one at a time since a large photo takes much memory
    /// meanwhile.
    loading: Option<(AttachmentId, Loading)>,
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
            loading: None,
            quads: None,
            draws: Vec::new(),
            outlines: None,
        }
    }

    /// Goes on uploading the image that decoded and starts on the next image without one, `picked` among
    /// them, drops those neither drawn nor `retained` and tells `unread` which don't decode.
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &ImageDrawData,
        picked: Option<&Arc<Attachment>>,
        retained: &BTreeSet<AttachmentId>,
        unread: &UnreadImages,
    ) {
        let used = |id: &AttachmentId| {
            retained.contains(id) || data.images.iter().any(|quad| quad.image == *id)
        };
        self.textures.retain(|id, _| used(id));
        self.loading.take_if(|(id, _)| !used(id));
        self.go_on(device, queue);
        if unread.set(self.unread()) {
            // The panels say so with the next frame.
            refine();
        }
        if self.loading.is_none() {
            let next = data
                .images
                .iter()
                .filter(|quad| !self.textures.contains_key(&quad.image))
                .find_map(|quad| {
                    let stored = quad.file.as_ref().map(|file| &file.0);
                    let picked = || picked.filter(|picked| picked.id() == quad.image);
                    let file = stored.or_else(picked)?;
                    Some((quad.image, Arc::clone(file)))
                });
            self.loading = next.map(|(id, file)| {
                let max_size = device.limits().max_texture_dimension_2d;
                (id, Loading::Decode(Decode::start(file, max_size)))
            });
        }
        let mut vertices: Vec<ImageVertex> = Vec::new();
        let mut outline: Vec<Vertex> = Vec::new();
        self.draws.clear();
        for quad in &data.images {
            if matches!(self.textures.get(&quad.image), Some(Ok(_))) {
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

    /// Takes the image that decoded and uploads the next part of it.
    fn go_on(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some((id, loading)) = self.loading.take() else {
            return;
        };
        let decoded = match loading {
            Loading::Upload(upload) => Ok(upload),
            Loading::Decode(mut decode) => {
                let Some(levels) = decode.landed() else {
                    self.loading = Some((id, Loading::Decode(decode)));
                    return;
                };
                levels.map(|levels| Upload::start(device, self.texture_format, levels))
            }
        };
        let texture = match decoded {
            Ok(mut upload) => {
                if !upload.go_on(queue) {
                    self.loading = Some((id, Loading::Upload(upload)));
                    refine();
                    return;
                }
                Ok(self.bind_group(device, &upload.texture))
            }
            Err(e) => {
                log::error!("a reference image does not decode: {e}");
                Err(e.into())
            }
        };
        self.textures.insert(id, texture);
    }

    /// Why the files that don't decode don't.
    fn unread(&self) -> BTreeMap<AttachmentId, Arc<str>> {
        let failed = |(id, texture): (&AttachmentId, &Result<_, Arc<str>>)| {
            Some((*id, Arc::clone(texture.as_ref().err()?)))
        };
        self.textures.iter().filter_map(failed).collect()
    }

    fn bind_group(&self, device: &wgpu::Device, texture: &wgpu::Texture) -> wgpu::BindGroup {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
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
        })
    }

    /// Whether an image with a texture is drawn.
    pub(super) const fn shown(&self) -> bool {
        self.quads.is_some()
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
            if let Some(Ok(texture)) = self.textures.get(image) {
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
