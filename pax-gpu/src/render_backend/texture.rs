use bytemuck::Pod;
use bytemuck::Zeroable;
use wgpu::BufferUsages;
use wgpu::IndexFormat;

use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use wgpu::util::DeviceExt;
use wgpu::TextureFormat;

use super::stencil::StencilRenderer;

// Quad topology and pipeline state are immutable. Each retained image owns its vertices.
pub(super) struct TextureRenderer {
    indices_buffer: wgpu::Buffer,
    texture_sampler: wgpu::Sampler,
    texture_pipeline: wgpu::RenderPipeline,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    decode_srgb: bool,
}

pub(crate) struct CachedTextureResource {
    pub bind_group: wgpu::BindGroup,
    pub width: u32,
    pub height: u32,
    // The binding includes tile-local globals; only its immutable image is shared.
    _image: Rc<ImageTexture>,
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct ImageTextureKey {
    identity: String,
    version: u64,
    width: u32,
    height: u32,
    // Alternate views share storage; downlevel adapters need one allocation per encoding.
    decode_srgb: Option<bool>,
}

struct ImageTexture {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    encoded_view: Option<wgpu::TextureView>,
    width: u32,
    height: u32,
}

// PAX-1014 comparison only. Ordinary builds retain no unused pixels; the private build knob
// permits measuring bounded content reuse without retaining canvases or their attachments.
const MAX_EXPERIMENT_IMAGE_RESIDENCY_BYTES: usize = 32 * 1024 * 1024;
const MAX_RETAINED_IMAGES: usize = 512;

/// A context-local weak index with optional byte-capped experimental ownership.
pub(super) struct ImageTextureCache {
    entries: HashMap<ImageTextureKey, Weak<ImageTexture>>,
    retained: VecDeque<(ImageTextureKey, Rc<ImageTexture>, usize)>,
    retained_bytes: usize,
    retention_budget: usize,
    supports_view_formats: bool,
}

impl ImageTextureCache {
    pub(super) fn new(supports_view_formats: bool) -> Self {
        let budget = option_env!("PAX_EXPERIMENT_IMAGE_RESIDENCY_BYTES")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        Self::with_retention_budget(supports_view_formats, budget)
    }
}

impl ImageTextureCache {
    pub(super) fn with_retention_budget(supports_view_formats: bool, bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            supports_view_formats,
            retained: VecDeque::new(),
            retained_bytes: 0,
            retention_budget: bytes.min(MAX_EXPERIMENT_IMAGE_RESIDENCY_BYTES),
        }
    }

    fn retain_recent(&mut self, key: ImageTextureKey, image: &Rc<ImageTexture>) {
        // Charge the single-mip RGBA8 payload. Driver overhead and independently live bindings
        // are not covered by this extra-retention cap.
        let Some(bytes) = (key.width as usize)
            .checked_mul(key.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            return;
        };
        if bytes > self.retention_budget || self.retention_budget == 0 {
            return;
        }
        if let Some(index) = self.retained.iter().position(|(entry, _, _)| entry == &key) {
            let existing = self.retained.remove(index).unwrap();
            self.retained.push_back(existing);
            return;
        }
        while self.retained_bytes + bytes > self.retention_budget
            || self.retained.len() >= MAX_RETAINED_IMAGES
        {
            let (_, _, released_bytes) = self.retained.pop_front().unwrap();
            self.retained_bytes -= released_bytes;
        }
        // Eviction drops only our Rc. A tile's binding (including pending work) remains valid.
        self.retained.push_back((key, Rc::clone(image), bytes));
        self.retained_bytes += bytes;
    }

    fn get_or_upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        identity: &str,
        version: u64,
        rgba: &[u8],
        width: u32,
        height: u32,
        decode_srgb: bool,
    ) -> (Rc<ImageTexture>, bool) {
        let key = ImageTextureKey {
            identity: identity.into(),
            version,
            width,
            height,
            decode_srgb: (!self.supports_view_formats).then_some(decode_srgb),
        };
        if let Some(image) = self.entries.get(&key).and_then(Weak::upgrade) {
            self.retain_recent(key, &image);
            return (image, false);
        }
        // Prune weak metadata once neither tile bindings nor the optional cache own the pixels.
        self.entries.retain(|_, image| image.strong_count() > 0);
        let image = Rc::new(ImageTexture::upload(
            device,
            queue,
            rgba,
            width,
            height,
            self.supports_view_formats,
            decode_srgb,
        ));
        self.entries.insert(key.clone(), Rc::downgrade(&image));
        self.retain_recent(key, &image);
        (image, true)
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }

    #[cfg(test)]
    pub(super) fn live_count(&self) -> usize {
        self.entries
            .values()
            .filter(|image| image.strong_count() > 0)
            .count()
    }
}

impl ImageTexture {
    fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba: &[u8],
        width: u32,
        height: u32,
        supports_view_formats: bool,
        decode_srgb: bool,
    ) -> Self {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Shared Retained Image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if supports_view_formats || decode_srgb {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: if supports_view_formats {
                &[wgpu::TextureFormat::Rgba8Unorm]
            } else {
                &[]
            },
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                aspect: wgpu::TextureAspect::All,
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let encoded_view = supports_view_formats.then(|| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(wgpu::TextureFormat::Rgba8Unorm),
                ..Default::default()
            })
        });
        Self {
            _texture: texture,
            view,
            encoded_view,
            width,
            height,
        }
    }
}

pub(crate) struct RetainedImageResource {
    pub image_key: String,
    pub vertices_buffer: wgpu::Buffer,
}

impl TextureRenderer {
    pub(super) fn new(
        device: &wgpu::Device,
        target_format: TextureFormat,
        sample_count: u32,
        alpha_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let texture_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Texture Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("textures.wgsl").into()),
        });

        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
                label: Some("texture_bind_group_layout"),
            });
        let texture_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Texture Pipeline Layout"),
                bind_group_layouts: &[&texture_bind_group_layout, alpha_layout],
                immediate_size: 0,
            });

        let texture_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Texture Pipeline"),
            layout: Some(&texture_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &texture_shader,
                entry_point: Some("vs_main"),
                buffers: &[TextureVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &texture_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: crate::render_backend::STENCIL_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Keep,
                    },
                    // Reflections and spatial back faces obey the same clip as front faces.
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Equal,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Keep,
                    },
                    read_mask: !0,
                    write_mask: !0,
                },
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        let texture_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            // UI images are commonly drawn smaller than their source asset size. Keep
            // minification linear as well so browser-surface tiling does not reintroduce obvious
            // nearest-neighbor aliasing when those assets land on a downsized tile.
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let indices_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Texture Quad Indices"),
            contents: bytemuck::cast_slice(&[1u16, 0, 2, 1, 2, 3]),
            usage: BufferUsages::INDEX,
        });
        Self {
            indices_buffer,
            texture_sampler,
            texture_pipeline,
            texture_bind_group_layout,
            // Ordinary browser/native UNORM outputs blend encoded values, as
            // vector fills do. Decoding only images there darkens their colors.
            // Keep the existing linear sampling for sRGB/float attachments.
            decode_srgb: !matches!(
                target_format,
                TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm
            ),
        }
    }

    pub(super) fn create_cached_texture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        globals: &wgpu::Buffer,
        cache: &mut ImageTextureCache,
        identity: &str,
        version: u64,
        rgba: &[u8],
        rgba_width: u32,
        rgba_height: u32,
    ) -> (CachedTextureResource, bool) {
        let (image, uploaded) = cache.get_or_upload(
            device,
            queue,
            identity,
            version,
            rgba,
            rgba_width,
            rgba_height,
            self.decode_srgb,
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    // Without alternate views, the cache already selected a texture
                    // whose default view has the required sampling encoding.
                    resource: wgpu::BindingResource::TextureView(if self.decode_srgb {
                        &image.view
                    } else {
                        image.encoded_view.as_ref().unwrap_or(&image.view)
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.texture_sampler),
                },
            ],
            label: Some("retained_texture_bind_group"),
        });

        (
            CachedTextureResource {
                bind_group,
                width: image.width,
                height: image.height,
                _image: image,
            },
            uploaded,
        )
    }

    pub fn create_retained_image_resource(
        &self,
        device: &wgpu::Device,
        image_key: String,
        verts: [TextureVertex; 4],
    ) -> RetainedImageResource {
        let vertices_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Retained Image Vertex Buffer"),
            contents: bytemuck::cast_slice(&verts),
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        });
        RetainedImageResource {
            image_key,
            vertices_buffer,
        }
    }

    #[allow(dead_code)]
    pub fn update_retained_image_resource(
        &self,
        queue: &wgpu::Queue,
        resource: &RetainedImageResource,
        verts: [TextureVertex; 4],
    ) {
        queue.write_buffer(&resource.vertices_buffer, 0, bytemuck::cast_slice(&verts));
    }

    #[allow(dead_code)]
    pub fn draw_retained_image(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        resolve_target: Option<&wgpu::TextureView>,
        stencil_renderer: &StencilRenderer,
        clear_target: bool,
        clear_color: wgpu::Color,
        texture: &CachedTextureResource,
        resource: &RetainedImageResource,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Retained Texture Encoder"),
        });

        {
            let (stencil_texture, stencil_index) = stencil_renderer.get_stencil();
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Retained Texture Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: if clear_target {
                            wgpu::LoadOp::Clear(clear_color)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: stencil_texture,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            render_pass.set_pipeline(&self.texture_pipeline);
            render_pass.set_bind_group(0, &texture.bind_group, &[]);
            render_pass.set_stencil_reference(stencil_index);
            render_pass.set_vertex_buffer(0, resource.vertices_buffer.slice(..));
            render_pass.set_index_buffer(self.indices_buffer.slice(..), IndexFormat::Uint16);
            render_pass.draw_indexed(0..6, 0, 0..1);
        }
        queue.submit(std::iter::once(encoder.finish()));
    }

    pub fn draw_retained_image_in_pass<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a CachedTextureResource,
        resource: &'a RetainedImageResource,
    ) {
        render_pass.set_pipeline(&self.texture_pipeline);
        render_pass.set_bind_group(0, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, resource.vertices_buffer.slice(..));
        render_pass.set_index_buffer(self.indices_buffer.slice(..), IndexFormat::Uint16);
        render_pass.draw_indexed(0..6, 0, 0..1);
    }
}

#[repr(C)]
#[derive(Debug, Default, Copy, Clone, Pod, Zeroable)]
pub(crate) struct TextureVertex {
    pub position: [f32; 4],
    pub texture_coord: [f32; 2],
    pub opacity: f32,
    pub camera_clip: [f32; 2],
}

impl TextureVertex {
    pub(crate) fn desc() -> wgpu::VertexBufferLayout<'static> {
        const ATTRIBS: [wgpu::VertexAttribute; 4] =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32, 3 => Float32x2];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TextureVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRIBS,
        }
    }
}

pub(crate) fn corners_to_texture_vertices(
    points: [[f32; 2]; 4],
    opacity: f32,
) -> [TextureVertex; 4] {
    [
        TextureVertex {
            position: [points[0][0], points[0][1], 0., 1.],
            texture_coord: [0.0, 0.0],
            opacity,
            camera_clip: [0.5, 1.],
        },
        TextureVertex {
            position: [points[1][0], points[1][1], 0., 1.],
            texture_coord: [1.0, 0.0],
            opacity,
            camera_clip: [0.5, 1.],
        },
        TextureVertex {
            position: [points[2][0], points[2][1], 0., 1.],
            texture_coord: [0.0, 1.0],
            opacity,
            camera_clip: [0.5, 1.],
        },
        TextureVertex {
            position: [points[3][0], points[3][1], 0., 1.],
            texture_coord: [1.0, 1.0],
            opacity,
            camera_clip: [0.5, 1.],
        },
    ]
}
