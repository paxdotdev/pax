use super::attachments::{Attachment, AttachmentUses, SurfaceSampleCache, SurfaceSamples};
use super::data::{GpuGlobals, GpuTransform};
use super::transform_pages::{self, TransformPages, TRANSFORMS_PER_PAGE};
use super::{physical_scissor_rect, ScissorRect};
use bytemuck::{Pod, Zeroable};
use lyon::tessellation::VertexBuffers;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use wgpu::{BufferUsages, Device, Queue, RenderPipeline};

#[cfg(any(target_arch = "wasm32", test))]
mod recent_geometry;

fn has_drawable_stencil_geometry(index_count: u32) -> bool {
    index_count > 0
}

#[derive(Clone)]
struct CachedStencilGeometry {
    buffer: wgpu::Buffer,
    index_offset: u64,
    index_count: u32,
    index_format: wgpu::IndexFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StencilStackEntry {
    clip_id: u32,
    geometry_signature: u64,
    // Pop must undo exactly the samples touched by push, even after a receiver moves.
    scissor: Option<(u32, u32, u32, u32)>,
}

#[derive(Default)]
pub(crate) struct PreparedStencilSync {
    popped: Vec<StencilStackEntry>,
    pushed: Vec<StencilStackEntry>,
}

impl PreparedStencilSync {
    pub(crate) fn is_empty(&self) -> bool {
        self.popped.is_empty() && self.pushed.is_empty()
    }

    fn cancel_matching_clips(&mut self) {
        // A new spatial fragment changes the stack prefix but often keeps the
        // same enclosing clips. No paint sees the intervening decrements.
        // Match once per occurrence; only the GPU work, not the stack, changes.
        if self.popped.is_empty() {
            return;
        }
        self.pushed.retain(|push| {
            if let Some(i) = self.popped.iter().position(|pop| pop == push) {
                self.popped.swap_remove(i);
                false
            } else {
                true
            }
        });
    }
}

/// One clip geometry instance to draw into the stencil buffer.
pub struct ClipDraw<'a, I = u16> {
    pub clip_id: u32,
    pub geometry_signature: u64,
    pub geometry: &'a VertexBuffers<Vertex, I>,
}

pub(crate) struct SceneClipDraw<'a> {
    pub draw: ClipDraw<'a, u32>,
    pub raster_bounds: Option<ScissorRect>,
}

/// Maintains the stencil stack used to render nested vector clips.
pub struct StencilRenderer {
    stencil_pipeline: Rc<RenderPipeline>,
    decrement_pipeline: Rc<RenderPipeline>,
    color_stencil_pipeline: Rc<RenderPipeline>,
    color_decrement_pipeline: Rc<RenderPipeline>,
    device: Device,
    attachment: OnceCell<StencilAttachment>,
    attachment_uses: Option<AttachmentUses>,
    shared_samples: RefCell<Option<SurfaceSamples>>,
    stencil_layer: u32,
    stencil_may_have_saturated: bool,
    stencil_geometry_stack: Vec<StencilStackEntry>,
    cached_geometry: HashMap<u64, CachedStencilGeometry>,
    #[cfg(target_arch = "wasm32")]
    recent_geometry: recent_geometry::RecentGeometry<CachedStencilGeometry>,
    width: u32,
    height: u32,
    sample_count: u32,
    stencil_bind_group: wgpu::BindGroup,
    transforms: Rc<RefCell<TransformPages>>,
}

enum StencilAttachment {
    Batched(Attachment),
    Standalone(wgpu::TextureView),
}

#[derive(Clone)]
pub(crate) struct StencilPipelineResources {
    stencil_pipeline: Rc<RenderPipeline>,
    decrement_pipeline: Rc<RenderPipeline>,
    color_stencil_pipeline: Rc<RenderPipeline>,
    color_decrement_pipeline: Rc<RenderPipeline>,
    stencil_bind_group_layout: Rc<wgpu::BindGroupLayout>,
    transform_layout: wgpu::BindGroupLayout,
    // Tile and capture renderers clone these resources within one WebGPU device.
    #[cfg(target_arch = "wasm32")]
    recent_geometry: recent_geometry::RecentGeometry<CachedStencilGeometry>,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
/// Tessellated stencil vertex.
pub struct Vertex {
    pub position: [f32; 2],
}

impl StencilRenderer {
    /// Create the stencil pipelines. The backing texture is allocated on first use.
    #[allow(dead_code)]
    pub fn new(
        device: &Device,
        width: u32,
        height: u32,
        sample_count: u32,
        color_format: wgpu::TextureFormat,
        globals: &wgpu::Buffer,
        clip_transforms: &wgpu::Buffer,
    ) -> Self {
        let resources = Self::create_pipeline_resources(device, sample_count, color_format);
        Self::with_pipeline_resources(
            device,
            width,
            height,
            sample_count,
            globals,
            Some(clip_transforms),
            resources,
            None,
        )
    }

    pub(super) fn with_pipeline_resources(
        device: &Device,
        width: u32,
        height: u32,
        sample_count: u32,
        globals: &wgpu::Buffer,
        clip_transforms: Option<&wgpu::Buffer>,
        resources: StencilPipelineResources,
        attachment_uses: Option<AttachmentUses>,
    ) -> Self {
        let transforms = Rc::new(RefCell::new(TransformPages::clips(
            device,
            resources.transform_layout.clone(),
            clip_transforms,
        )));
        Self::with_transform_pages(
            device,
            width,
            height,
            sample_count,
            globals,
            resources,
            transforms,
            attachment_uses,
        )
    }

    pub(crate) fn with_shared_transforms(
        device: &Device,
        width: u32,
        height: u32,
        sample_count: u32,
        globals: &wgpu::Buffer,
        source: &Self,
        resources: StencilPipelineResources,
    ) -> Self {
        // Mask-source captures have their own stencil texture/stack but use the
        // same scene clip IDs, including pages allocated after the first capture.
        Self::with_transform_pages(
            device,
            width,
            height,
            sample_count,
            globals,
            resources,
            Rc::clone(&source.transforms),
            source.attachment_uses.clone(),
        )
    }

    fn with_transform_pages(
        device: &Device,
        width: u32,
        height: u32,
        sample_count: u32,
        globals: &wgpu::Buffer,
        resources: StencilPipelineResources,
        transforms: Rc<RefCell<TransformPages>>,
        attachment_uses: Option<AttachmentUses>,
    ) -> Self {
        let stencil_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: resources.stencil_bind_group_layout.as_ref(),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
            label: Some("stencil_bind_group"),
        });
        Self {
            stencil_pipeline: resources.stencil_pipeline,
            decrement_pipeline: resources.decrement_pipeline,
            color_stencil_pipeline: resources.color_stencil_pipeline,
            color_decrement_pipeline: resources.color_decrement_pipeline,
            device: device.clone(),
            attachment: OnceCell::new(),
            attachment_uses,
            shared_samples: RefCell::new(None),
            width,
            height,
            sample_count,
            stencil_layer: 0,
            stencil_may_have_saturated: false,
            stencil_geometry_stack: vec![],
            cached_geometry: HashMap::new(),
            #[cfg(target_arch = "wasm32")]
            recent_geometry: resources.recent_geometry,
            stencil_bind_group,
            transforms,
        }
    }

    pub(crate) fn create_pipeline_resources(
        device: &Device,
        sample_count: u32,
        color_format: wgpu::TextureFormat,
    ) -> StencilPipelineResources {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Stencil Shader"),
            source: wgpu::ShaderSource::Wgsl(super::stencil_shader_source().into()),
        });

        let stencil_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
                label: Some("stencil_bind_group_layout"),
            });

        let transform_layout = transform_pages::layout(device);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Stencil Pipeline Layout"),
            bind_group_layouts: &[&stencil_bind_group_layout, &transform_layout],
            immediate_size: 0,
        });

        fn create_pipeline(
            device: &Device,
            shader: &wgpu::ShaderModule,
            pipeline_layout: &wgpu::PipelineLayout,
            label: &'static str,
            sample_count: u32,
            color_target: Option<wgpu::TextureFormat>,
            stencil_op: wgpu::StencilOperation,
        ) -> RenderPipeline {
            let color_targets: Vec<Option<wgpu::ColorTargetState>> = match color_target {
                Some(format) => vec![Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
                None => vec![None],
            };

            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_main"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                    }],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs_main"),
                    targets: &color_targets,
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
                            compare: wgpu::CompareFunction::Always,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: stencil_op,
                        },
                        // Reflections and spatial back faces obey the same clip as front faces.
                        back: wgpu::StencilFaceState {
                            compare: wgpu::CompareFunction::Always,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: stencil_op,
                        },
                        read_mask: !0,
                        write_mask: !0,
                    },
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: sample_count,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        }

        // Main stencil pipeline for incrementing
        let stencil_pipeline = create_pipeline(
            device,
            &shader,
            &pipeline_layout,
            "Stencil Pipeline",
            sample_count,
            None,
            wgpu::StencilOperation::IncrementClamp,
        );
        let color_stencil_pipeline = create_pipeline(
            device,
            &shader,
            &pipeline_layout,
            "Color Stencil Pipeline",
            sample_count,
            Some(color_format),
            wgpu::StencilOperation::IncrementClamp,
        );
        let decrement_pipeline = create_pipeline(
            device,
            &shader,
            &pipeline_layout,
            "Decrement Pipeline",
            sample_count,
            None,
            wgpu::StencilOperation::DecrementClamp,
        );
        let color_decrement_pipeline = create_pipeline(
            device,
            &shader,
            &pipeline_layout,
            "Color Decrement Pipeline",
            sample_count,
            Some(color_format),
            wgpu::StencilOperation::DecrementClamp,
        );

        StencilPipelineResources {
            stencil_pipeline: Rc::new(stencil_pipeline),
            decrement_pipeline: Rc::new(decrement_pipeline),
            color_stencil_pipeline: Rc::new(color_stencil_pipeline),
            color_decrement_pipeline: Rc::new(color_decrement_pipeline),
            stencil_bind_group_layout: Rc::new(stencil_bind_group_layout),
            transform_layout,
            #[cfg(target_arch = "wasm32")]
            recent_geometry: recent_geometry::RecentGeometry::new(),
        }
    }

    fn create_stencil_texture(
        device: &Device,
        width: u32,
        height: u32,
        sample_count: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Stencil Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: crate::render_backend::STENCIL_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    }

    pub fn resize(&mut self, device: &Device, width: u32, height: u32) {
        // Resize discards pending commands, including a clear that may
        // already have reset the CPU clip stack. Discard the old stencil
        // too, even when a logical resize kept the same physical extent.
        self.release_attachment();
        self.device = device.clone();
        self.width = width;
        self.height = height;
    }

    pub(super) fn release_attachment(&mut self) -> bool {
        let shared = self.shared_samples.get_mut().take().is_some();
        self.detach_attachment() || shared
    }

    fn detach_attachment(&mut self) -> bool {
        // The replacement attachment has no increments to undo.
        self.stencil_geometry_stack.clear();
        self.stencil_layer = 0;
        self.attachment.take().is_some()
    }

    // The calling pass clears the borrowed stencil before applying its
    // already prepared clip operations. Keep the local stack intact here.
    pub(super) fn borrow_samples(&mut self, cache: &SurfaceSampleCache) -> bool {
        if self.has_attachment() {
            return false;
        }
        let Some(uses) = &self.attachment_uses else {
            return false;
        };
        let key = (
            self.width,
            self.height,
            super::STENCIL_FORMAT,
            self.sample_count,
        );
        let Some((samples, attachment)) = SurfaceSamples::acquire(cache, key, uses, || {
            let (texture, view) = Self::create_stencil_texture(
                &self.device,
                self.width,
                self.height,
                self.sample_count,
            );
            Attachment::new(texture, view, uses)
        }) else {
            return false;
        };
        *self.shared_samples.get_mut() = Some(samples);
        self.attachment = StencilAttachment::Batched(attachment).into();
        true
    }

    pub(super) fn finish_shared_samples(&mut self) {
        if self
            .shared_samples
            .get_mut()
            .as_mut()
            .is_some_and(SurfaceSamples::finish)
        {
            self.detach_attachment();
        }
    }

    fn create_cached_geometry<I: Pod + Into<u32>>(
        device: &Device,
        geometry: &VertexBuffers<Vertex, I>,
    ) -> CachedStencilGeometry {
        let vertices: &[u8] = bytemuck::cast_slice(&geometry.vertices);
        // The compound projection of an indexed mesh can exceed 64K stencil
        // vertices. Keep the compact GPU representation for ordinary clips.
        let small =
            std::mem::size_of::<I>() == 2 || geometry.vertices.len() <= usize::from(u16::MAX) + 1;
        let index_format = if small {
            wgpu::IndexFormat::Uint16
        } else {
            wgpu::IndexFormat::Uint32
        };
        let index_bytes = geometry.indices.len() * index_format.byte_size();
        let index_offset = vertices.len() as u64;
        let size =
            (index_offset + index_bytes as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        // Keep uploads immutable. Earlier draws and other tiles can still
        // refer to this buffer after the clip takes on a different shape.
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Stencil geometry"),
            size,
            usage: BufferUsages::VERTEX | BufferUsages::INDEX,
            mapped_at_creation: size != 0,
        });
        if size != 0 {
            let mut mapped = buffer.slice(..).get_mapped_range_mut();
            let (positions, rest) = mapped.split_at_mut(vertices.len());
            positions.copy_from_slice(vertices);
            let destination = &mut rest[..index_bytes];
            if index_format.byte_size() == std::mem::size_of::<I>() {
                destination.copy_from_slice(bytemuck::cast_slice(&geometry.indices));
            } else {
                for (out, &index) in bytemuck::cast_slice_mut::<u8, u16>(destination)
                    .iter_mut()
                    .zip(&geometry.indices)
                {
                    *out = index.into() as u16;
                }
            }
            drop(mapped);
            buffer.unmap();
        }
        CachedStencilGeometry {
            buffer,
            index_offset,
            index_count: geometry.indices.len() as u32,
            index_format,
        }
    }

    fn ensure_cached_geometry<I: Pod + Into<u32>>(
        &mut self,
        device: &Device,
        signature: u64,
        geometry: &VertexBuffers<Vertex, I>,
    ) {
        self.cached_geometry.entry(signature).or_insert_with(|| {
            let upload = || Self::create_cached_geometry(device, geometry);
            // Only retained scene clips use u32 indices. Standalone u16
            // callers own their upload lifetime and have no sibling tiles.
            #[cfg(target_arch = "wasm32")]
            if std::mem::size_of::<I>() == std::mem::size_of::<u32>() {
                return self.recent_geometry.get_or_upload(geometry, upload);
            }
            upload()
        });
    }

    pub fn sync_stencil_stack(
        &mut self,
        device: &Device,
        queue: &Queue,
        depth: u32,
        clips: &[ClipDraw<'_>],
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Stencil Sync Encoder"),
        });
        self.encode_stencil_stack_sync(device, &mut encoder, depth, clips);
        queue.submit(std::iter::once(encoder.finish()));
    }

    pub fn encode_stencil_stack_sync(
        &mut self,
        device: &Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: u32,
        clips: &[ClipDraw<'_>],
    ) {
        let surface = Some((0, 0, self.width, self.height));
        let prepared = self.prepare_stack(device, depth, clips.iter().map(|clip| (clip, surface)));
        self.encode_stencil_pass(encoder, &prepared);
    }

    pub(crate) fn encode_stencil_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        prepared: &PreparedStencilSync,
    ) {
        if prepared.is_empty() {
            return;
        }

        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Stencil Sync Pass"),
                color_attachments: &[None],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self.attachment_view(),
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
            self.encode_prepared_stencil_sync(&mut render_pass, prepared, false);
        }
    }

    pub(crate) fn prepare_stencil_stack_sync(
        &mut self,
        device: &Device,
        depth: u32,
        clips: &[SceneClipDraw<'_>],
        globals: GpuGlobals,
    ) -> PreparedStencilSync {
        let (width, height) = (self.width, self.height);
        let mut prepared = self.prepare_stack(
            device,
            depth,
            clips.iter().map(|clip| {
                let scissor = physical_scissor_rect(
                    clip.raster_bounds,
                    globals.dpr,
                    globals.origin,
                    width,
                    height,
                );
                (&clip.draw, scissor)
            }),
        );
        if !self.stencil_may_have_saturated {
            prepared.cancel_matching_clips();
        }
        prepared
    }

    fn prepare_stack<'a, I: Pod + Into<u32>>(
        &mut self,
        device: &Device,
        depth: u32,
        clips: impl Iterator<Item = (&'a ClipDraw<'a, I>, Option<(u32, u32, u32, u32)>)>,
    ) -> PreparedStencilSync {
        let mut prepared = PreparedStencilSync::default();
        // After Stencil8 clamps, a pop and push need not be inverses, even
        // after returning to a shallower stack. Empty starts at zero again.
        if self.stencil_layer == 0 {
            self.stencil_may_have_saturated = false;
        }
        while self.stencil_layer > depth {
            let Some(entry) = self.stencil_geometry_stack.pop() else {
                log::error!("geometry stack shouldn't be embty when stencil layer > 0");
                break;
            };
            prepared.popped.push(entry);
            self.stencil_layer = self.stencil_layer.saturating_sub(1);
        }

        for (clip, scissor) in clips {
            self.ensure_cached_geometry(device, clip.geometry_signature, clip.geometry);
            let entry = StencilStackEntry {
                clip_id: clip.clip_id,
                geometry_signature: clip.geometry_signature,
                scissor,
            };
            self.stencil_geometry_stack.push(entry);
            self.stencil_layer += 1;
            prepared.pushed.push(entry);
        }

        self.stencil_may_have_saturated |= self.stencil_layer > u8::MAX as u32;
        prepared
    }

    pub(crate) fn encode_prepared_stencil_sync<'pass>(
        &'pass self,
        render_pass: &mut wgpu::RenderPass<'pass>,
        prepared: &'pass PreparedStencilSync,
        has_color_attachment: bool,
    ) {
        if prepared.is_empty() {
            return;
        }

        render_pass.set_bind_group(0, &self.stencil_bind_group, &[]);

        if !prepared.popped.is_empty() {
            let pipeline = if has_color_attachment {
                self.color_decrement_pipeline.as_ref()
            } else {
                self.decrement_pipeline.as_ref()
            };
            render_pass.set_pipeline(pipeline);
            for entry in &prepared.popped {
                self.draw_stencil_entry(render_pass, entry);
            }
        }

        if !prepared.pushed.is_empty() {
            let pipeline = if has_color_attachment {
                self.color_stencil_pipeline.as_ref()
            } else {
                self.stencil_pipeline.as_ref()
            };
            render_pass.set_pipeline(pipeline);
            for entry in &prepared.pushed {
                self.draw_stencil_entry(render_pass, entry);
            }
        }
    }

    fn draw_stencil_entry<'pass>(
        &'pass self,
        render_pass: &mut wgpu::RenderPass<'pass>,
        entry: &StencilStackEntry,
    ) {
        let Some((x, y, width, height)) = entry.scissor else {
            return;
        };
        let Some(cached_geometry) = self.cached_geometry.get(&entry.geometry_signature) else {
            log::error!(
                "missing cached stencil geometry for signature {}",
                entry.geometry_signature
            );
            return;
        };
        // A reactive mask can legitimately pass through an empty/tiny path
        // while its geometry is being inserted or animated. WGPU rejects
        // slices of the zero-length buffers cached for that geometry, and a
        // zero-index stencil draw has no effect anyway.
        if !has_drawable_stencil_geometry(cached_geometry.index_count) {
            return;
        }
        render_pass.set_bind_group(
            1,
            self.transforms
                .borrow()
                .bind_group(&self.device, entry.clip_id as usize / TRANSFORMS_PER_PAGE),
            &[],
        );
        render_pass.set_vertex_buffer(
            0,
            cached_geometry.buffer.slice(..cached_geometry.index_offset),
        );
        render_pass.set_index_buffer(
            cached_geometry.buffer.slice(cached_geometry.index_offset..),
            cached_geometry.index_format,
        );
        render_pass.set_scissor_rect(x, y, width, height);
        let slot = (entry.clip_id as usize % TRANSFORMS_PER_PAGE) as u32;
        render_pass.draw_indexed(0..cached_geometry.index_count, 0, slot..slot + 1);
    }

    pub(crate) fn update_transforms(&mut self, queue: &Queue, transforms: &[GpuTransform]) {
        self.transforms.borrow_mut().update(queue, transforms);
    }

    pub fn needs_stack_sync(&self, depth: u32, clips: &[ClipDraw<'_>]) -> bool {
        self.has_stack_change(depth, clips.len())
    }

    pub(super) fn has_stack_change(&self, depth: u32, pushes: usize) -> bool {
        self.stencil_layer > depth || pushes > 0
    }

    pub fn retain_cached_resources(
        &mut self,
        active_signatures: &HashSet<u64>,
        _active_clip_ids: &HashSet<u32>,
    ) {
        self.retain_geometry(active_signatures);
    }

    pub(super) fn retain_geometry(&mut self, active_signatures: &HashSet<u64>) {
        let stack_signatures: HashSet<u64> = self
            .stencil_geometry_stack
            .iter()
            .map(|entry| entry.geometry_signature)
            .collect();
        self.cached_geometry.retain(|signature, _| {
            active_signatures.contains(signature) || stack_signatures.contains(signature)
        });
    }

    pub fn get_stencil(&self) -> (&wgpu::TextureView, u32) {
        (self.attachment_view(), self.stencil_layer)
    }

    pub(super) fn clip_depth(&self) -> u32 {
        self.stencil_layer
    }

    pub(super) fn attachment_bytes(&self) -> u64 {
        if let Some(samples) = self.shared_samples.borrow().as_ref() {
            return samples.resident_bytes();
        }
        if self.attachment.get().is_none() {
            return 0;
        }
        // Depth24PlusStencil8 has no single copyable aspect. Budget its nominal
        // packed storage; the driver's actual allocation can be larger.
        let bytes = match super::STENCIL_FORMAT {
            wgpu::TextureFormat::Stencil8 => 1,
            wgpu::TextureFormat::Depth24PlusStencil8 => 4,
            _ => unreachable!("unsupported Pax stencil format"),
        };
        u64::from(self.width) * u64::from(self.height) * u64::from(self.sample_count) * bytes
    }

    pub(super) fn exclusive_attachment_bytes(&self) -> u64 {
        if self
            .shared_samples
            .borrow()
            .as_ref()
            .is_some_and(SurfaceSamples::has_other_owners)
        {
            0
        } else {
            self.attachment_bytes()
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn resident_transform_pages(&self) -> Vec<usize> {
        self.transforms.borrow().resident_pages()
    }

    pub(super) fn has_attachment(&self) -> bool {
        self.attachment.get().is_some()
    }

    pub(crate) fn stencil_view_clone(&self) -> wgpu::TextureView {
        self.attachment_view().clone()
    }

    fn attachment_view(&self) -> &wgpu::TextureView {
        // The backend supplies a batch lifetime. Standalone low-level users keep
        // wgpu's normal handle lifetime because they own their own submission API.
        match self.attachment.get_or_init(|| {
            // Standalone clip passes and overlapping tiles use private storage.
            // Retire any idle reference left from a previous shared redraw.
            self.shared_samples.borrow_mut().take();
            let (texture, view) = Self::create_stencil_texture(
                &self.device,
                self.width,
                self.height,
                self.sample_count,
            );
            match &self.attachment_uses {
                Some(uses) => StencilAttachment::Batched(Attachment::new(texture, view, uses)),
                None => StencilAttachment::Standalone(view),
            }
        }) {
            StencilAttachment::Batched(attachment) => attachment.view(),
            StencilAttachment::Standalone(view) => view,
        }
    }

    pub fn clear(&mut self, device: &Device, queue: &Queue) {
        if let Some(commands) = self.clear_commands(device) {
            queue.submit([commands]);
        }
    }

    pub(super) fn clear_commands(&mut self, device: &Device) -> Option<wgpu::CommandBuffer> {
        if !self.reset_for_clear() {
            return None;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Stencil Clear Encoder"),
        });
        self.encode_allocated_clear(&mut encoder);
        Some(encoder.finish())
    }

    pub fn encode_clear(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.reset_for_clear() {
            self.encode_allocated_clear(encoder);
        }
    }

    fn reset_for_clear(&mut self) -> bool {
        self.stencil_layer = 0;
        self.stencil_geometry_stack.clear();
        // New wgpu stencil textures load as zero. Only existing stencil values
        // need an encoded clear before their next clip or depth pass.
        self.attachment.get().is_some()
    }

    pub(super) fn reset_for_capture(
        &mut self,
    ) -> Option<wgpu::RenderPassDepthStencilAttachment<'_>> {
        self.reset_for_clear().then(|| self.clear_attachment())
    }

    fn clear_attachment(&self) -> wgpu::RenderPassDepthStencilAttachment<'_> {
        wgpu::RenderPassDepthStencilAttachment {
            view: self.attachment_view(),
            depth_ops: None,
            stencil_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0),
                store: wgpu::StoreOp::Store,
            }),
        }
    }

    fn encode_allocated_clear(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Stencil Clear Pass"),
            color_attachments: &[None],
            depth_stencil_attachment: Some(self.clear_attachment()),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        render_pass.set_pipeline(self.stencil_pipeline.as_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(clip_id: u32) -> StencilStackEntry {
        StencilStackEntry {
            clip_id,
            geometry_signature: 7,
            scissor: Some((0, 0, 40, 60)),
        }
    }

    #[test]
    fn spatial_region_change_reuses_shared_clips_once_per_occurrence() {
        let [old, new, a, b] = [1, 2, 3, 4].map(entry);
        let mut sync = PreparedStencilSync {
            popped: vec![b, a, a, old],
            pushed: vec![new, b, b, a],
        };
        sync.cancel_matching_clips();
        assert_eq!(sync.popped.len(), 2);
        assert!(sync.popped.contains(&old) && sync.popped.contains(&a));
        assert_eq!(sync.pushed, [new, b]);
    }

    #[test]
    fn stencil_reuse_requires_identical_geometry_transform_and_scissor() {
        let a = entry(1);
        for changed in [
            entry(2),
            StencilStackEntry {
                geometry_signature: 8,
                ..a
            },
            StencilStackEntry {
                scissor: Some((1, 0, 40, 60)),
                ..a
            },
            StencilStackEntry { scissor: None, ..a },
        ] {
            let mut sync = PreparedStencilSync {
                popped: vec![a],
                pushed: vec![changed],
            };
            sync.cancel_matching_clips();
            assert_eq!(sync.popped, [a]);
            assert_eq!(sync.pushed, [changed]);
        }
    }

    #[test]
    fn rearranging_the_same_stencil_clips_needs_no_draws() {
        let [a, b] = [1, 2].map(entry);
        let mut sync = PreparedStencilSync {
            popped: vec![b, a],
            pushed: vec![b, a],
        };
        sync.cancel_matching_clips();
        assert!(sync.is_empty());
    }

    #[test]
    fn empty_stencil_geometry_is_not_submitted_to_wgpu() {
        assert!(!has_drawable_stencil_geometry(0));
        assert!(has_drawable_stencil_geometry(3));
    }
}
