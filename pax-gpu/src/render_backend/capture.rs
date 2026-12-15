//! Shared retained subtree surfaces for opacity composition and detached alpha sources. Scratch
//! attachments use the active capture domain; retained textures store intersecting bounds with
//! bounded spare capacity for opacity captures whose physical bounds animate.
use super::*;
use bytemuck::Zeroable;
use wgpu::util::DeviceExt;
use wgpu::Buffer;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum CaptureKey {
    Opacity(u32, u32),
    #[cfg(feature = "3d")]
    Presentation(u64, u32),
    #[cfg(feature = "3d")]
    DepthBand(u64, u32),
    #[cfg(feature = "3d")]
    SpatialGroup(u64, u32),
    #[cfg(feature = "3d")]
    SpatialVisibility(u64, u64, u64),
    #[cfg(feature = "3d")]
    SpatialOpacity(u64, u32, u32, usize),
    Alpha(u32),
    #[cfg(feature = "shaders")]
    EffectSource(u32),
    #[cfg(feature = "shaders")]
    EffectOutput(u32),
}

enum CaptureBlend {
    SourceOver,
    #[cfg(feature = "3d")]
    Replace,
    #[cfg(feature = "3d")]
    Add,
}

fn capture_texture_size(
    key: CaptureKey,
    current: Option<(u32, u32)>,
    required: (u32, u32),
    domain: (u32, u32),
) -> (u32, u32) {
    if !matches!(key, CaptureKey::Opacity(..)) {
        // Other capture kinds apply their own sizing policy after this base calculation.
        return required;
    }
    if let Some((width, height)) = current {
        if width >= required.0
            && height >= required.1
            && u64::from(width) * u64::from(height)
                <= (u64::from(required.0) * u64::from(required.1)).saturating_mul(2)
        {
            return (width, height);
        }
    }
    // A little headroom absorbs pixel-sized changes in rotated bounds. Recompute both axes
    // from the current rect on growth or substantial shrink: independent lifetime maxima
    // would retain a large square after alternating wide/thin and narrow/tall content.
    // Every live opacity allocation stays within twice its current logical area.
    let grow = |size: u32, limit: u32| size.saturating_add(size / 8).min(limit);
    (grow(required.0, domain.0), grow(required.1, domain.1))
}

struct CachedGroup {
    presentation_label: String,
    signature: u64,
    domain_size: (u32, u32),
    globals: GpuGlobals,
    rect: (u32, u32, u32, u32),
    texture: Texture,
    bind_group: BindGroup,
    vertices: Buffer,
}

pub(super) struct PipelineResources {
    pipeline: RenderPipeline,
    #[cfg(feature = "3d")]
    replacement_pipeline: RenderPipeline,
    #[cfg(feature = "3d")]
    additive_pipeline: RenderPipeline,
    layout: BindGroupLayout,
    sampler: wgpu::Sampler,
}

pub(super) struct RetainedSurfaces {
    resources: Rc<PipelineResources>,
    groups: HashMap<CaptureKey, CachedGroup>,
    scratch: Vec<CaptureTarget>,
    stencils: Vec<((u32, u32), StencilRenderer)>,
    pub(super) stack: Vec<CaptureTarget>,
}

pub(super) struct CaptureDomain {
    globals: GpuGlobals,
    size: (u32, u32),
    stencil: StencilRenderer,
    uses_surface_color: bool,
}

impl CachedGroup {
    fn logical_rect(&self) -> [f32; 4] {
        let (x, y, w, h) = self.rect;
        [
            self.globals.origin[0] + x as f32 / self.globals.dpr[0],
            self.globals.origin[1] + y as f32 / self.globals.dpr[1],
            w as f32 / self.globals.dpr[0],
            h as f32 / self.globals.dpr[1],
        ]
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 2],
    uv: [f32; 2],
    opacity: f32,
}

impl RetainedSurfaces {
    pub(super) fn retain_stencil_resources(&mut self, signatures: &HashSet<u64>) {
        for (_, stencil) in &mut self.stencils {
            stencil.retain_geometry(signatures);
        }
    }

    pub(super) fn memory_totals(&self) -> (TextureMemory, TextureMemory, usize) {
        let mut groups = TextureMemory::default();
        for group in self.groups.values() {
            groups.add(&group.texture);
        }
        let mut scratch = TextureMemory::default();
        for target in self.scratch.iter().chain(&self.stack) {
            scratch.add(&target.texture);
            if let Some(msaa) = &target.multisampled_target {
                scratch.add(msaa.texture());
            }
        }
        (groups, scratch, self.stack.len())
    }
    #[cfg(feature = "shaders")]
    pub(super) fn effect_source(&self, key: CaptureKey) -> (Texture, [f32; 4]) {
        let group = &self.groups[&key];
        (group.texture.clone(), group.logical_rect())
    }

    pub(super) fn texture_view(
        &self,
        key: CaptureKey,
        globals: GpuGlobals,
    ) -> (TextureView, (u32, u32, u32, u32)) {
        let group = &self.groups[&key];
        let rect = group.logical_rect();
        let rect = (
            ((rect[0] - globals.origin[0]) * globals.dpr[0])
                .round()
                .max(0.0) as u32,
            ((rect[1] - globals.origin[1]) * globals.dpr[1])
                .round()
                .max(0.0) as u32,
            group.rect.2,
            group.rect.3,
        );
        (group.texture.create_view(&Default::default()), rect)
    }

    fn new(backend: &RenderBackend<'_>) -> Self {
        Self {
            resources: backend
                .context
                .capture_pipeline_resources(VectorPipelineKey {
                    format: backend.surface_config.format,
                    sample_count: backend.sample_count,
                }),
            groups: HashMap::new(),
            scratch: Vec::new(),
            stencils: Vec::new(),
            stack: Vec::new(),
        }
    }
}

impl PipelineResources {
    pub(super) fn new(device: &wgpu::Device, key: VectorPipelineKey) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Retained surface sampling"),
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Premultiplied subtree composition"),
            source: wgpu::ShaderSource::Wgsl(include_str!("opacity.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Retained surface pipeline layout"),
            bind_group_layouts: &[&layout],
            immediate_size: 0,
        });
        let make_pipeline = |blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Retained surface pipeline"), layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: Some("fs_main"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: key.format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(), depth_stencil: None,
            multisample: wgpu::MultisampleState { count: key.sample_count, ..Default::default() },
            multiview_mask: None, cache: None,
        })
        };
        let pipeline = make_pipeline(Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        #[cfg(feature = "3d")]
        let replacement_pipeline = make_pipeline(None);
        #[cfg(feature = "3d")]
        let additive_pipeline = make_pipeline(Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        }));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Retained surface sampler"),
            // Preserve the original default nearest sampling. A logical crop can end before
            // spare capacity; nearest sampling never blends in untouched padding texels.
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Self {
            pipeline,
            #[cfg(feature = "3d")]
            replacement_pipeline,
            #[cfg(feature = "3d")]
            additive_pipeline,
            layout,
            sampler,
        }
    }
}

impl RenderBackend<'_> {
    pub(crate) fn retain_captures(&mut self, active: &HashSet<CaptureKey>) {
        #[cfg(feature = "shaders")]
        if let Some(effects) = &mut self.effects {
            effects.retain(
                &active
                    .iter()
                    .filter_map(|k| match k {
                        CaptureKey::EffectOutput(id) => Some(*id),
                        _ => None,
                    })
                    .collect(),
            );
        }

        if let Some(surfaces) = &mut self.retained_surfaces {
            surfaces.groups.retain(|key, _| active.contains(key));
            surfaces.scratch.retain(|target| {
                let size = (target.texture.width(), target.texture.height());
                size == (self.surface_config.width, self.surface_config.height)
                    || surfaces.groups.values().any(|g| g.domain_size == size)
            });
            surfaces
                .stencils
                .retain(|(size, _)| surfaces.groups.values().any(|g| g.domain_size == *size));
            if surfaces.groups.is_empty() {
                surfaces.scratch.clear();
                surfaces.stencils.clear();
            }
        }
    }

    pub(crate) fn reset_captures(&mut self) {
        self.retained_surfaces = None;
        #[cfg(feature = "shaders")]
        {
            self.effects = None;
        }
    }

    pub(crate) fn capture_is_cached(&self, key: CaptureKey, signature: u64) -> bool {
        self.retained_surfaces
            .as_ref()
            .and_then(|surfaces| surfaces.groups.get(&key))
            .is_some_and(|g| g.signature == signature)
    }

    /// A capture keeps the scene's logical coordinates while moving its pixel
    /// origin. Nested captures restore both the parent's globals and stencil.
    pub(crate) fn begin_bounded_capture(&mut self, bounds: ScissorRect) -> bool {
        let Some((x, y, width, height)) = physical_scissor_rect(
            Some(bounds),
            self.globals.dpr,
            self.globals.origin,
            self.surface_config.width,
            self.surface_config.height,
        ) else {
            return false;
        };
        // Quantized spare capacity avoids replacing attachments for every small
        // pose change; unused pixels never enter the retained copy rectangle.
        let width = width
            .next_multiple_of(64)
            .min(self.surface_config.width - x);
        let height = height
            .next_multiple_of(64)
            .min(self.surface_config.height - y);
        // Reserve the same samples the subsequent parent clear will use,
        // including on a newly promoted tile with no resident private samples.
        if self.share_surface_samples
            && self.config.reduce_attachment_memory
            && self.pending_clear
            && self.source_domain.is_none()
            && self
                .retained_surfaces
                .as_ref()
                .is_none_or(|s| s.stack.is_empty())
            && (width, height) == self.surface_size()
        {
            self.acquire_surface_samples();
        }
        if self.retained_surfaces.is_none() {
            self.retained_surfaces = Some(RetainedSurfaces::new(self));
        }
        let surfaces = self.retained_surfaces.as_mut().unwrap();
        let mut stencil = surfaces
            .stencils
            .iter()
            .position(|(size, _)| *size == (width, height))
            .map(|index| surfaces.stencils.swap_remove(index).1)
            .unwrap_or_else(|| {
                StencilRenderer::with_shared_transforms(
                    &self.device,
                    width,
                    height,
                    self.sample_count,
                    &self.globals_buffer,
                    &self.stencil_renderer,
                    self.context
                        .stencil_pipeline_resources(self.surface_config.format, self.sample_count),
                )
            });
        std::mem::swap(&mut self.stencil_renderer, &mut stencil);
        // The first full-surface group can use the parent's samples until
        // its resolve. The pending parent clear then replaces every sample.
        // Never lend them to nested groups or across a change of domain.
        let uses_surface_color = self.config.reduce_attachment_memory
            && self.pending_clear
            && self.source_domain.is_none()
            && surfaces.stack.is_empty()
            && self.multisampled_target.get().is_some_and(|color| {
                (color.texture().width(), color.texture().height()) == (width, height)
            });
        let parent = CaptureDomain {
            globals: self.globals,
            size: (self.surface_config.width, self.surface_config.height),
            stencil,
            uses_surface_color,
        };
        self.globals.origin[0] += x as f32 / self.globals.dpr[0];
        self.globals.origin[1] += y as f32 / self.globals.dpr[1];
        self.globals.resolution = [
            width as f32 / self.globals.dpr[0],
            height as f32 / self.globals.dpr[1],
        ];
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.stage_bounded_capture_globals(true);
        self.begin_capture_in_domain(Some(parent));
        true
    }

    pub(super) fn stage_bounded_capture_globals(&mut self, clear_stencil: bool) {
        // Keep domain changes in the retained command stream. A command buffer
        // per small group would exhaust Metal's queue during letter animation.
        let mut encoder = self.take_retained_encoder();
        write_staged_buffer(
            &mut self.staging_belt,
            &mut encoder,
            &self.globals_buffer,
            bytemuck::bytes_of(&self.globals),
        );
        self.staging_belt_pending_recall = true;
        self.needs_device_poll = true;
        if clear_stencil {
            self.stencil_renderer.encode_clear(&mut encoder);
        }
        self.retained_encoder = Some(encoder);
    }

    #[cfg(any(feature = "3d", test))]
    pub(crate) fn begin_capture(&mut self) {
        self.begin_capture_in_domain(None);
    }

    fn begin_capture_in_domain(&mut self, mut parent: Option<CaptureDomain>) {
        if self.retained_surfaces.is_none() {
            self.retained_surfaces = Some(RetainedSurfaces::new(self));
        }
        let mut scratch = self
            .retained_surfaces
            .as_mut()
            .unwrap()
            .scratch
            .iter()
            .position(|target| {
                target.texture.width() == self.surface_config.width
                    && target.texture.height() == self.surface_config.height
            })
            .map(|index| {
                self.retained_surfaces
                    .as_mut()
                    .unwrap()
                    .scratch
                    .swap_remove(index)
            })
            .unwrap_or_else(|| {
                if let Some(diagnostics) = &mut self.memory_diagnostics {
                    diagnostics.scratch_allocations += 1;
                }
                let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Capture scratch tile"),
                    size: wgpu::Extent3d {
                        width: self.surface_config.width,
                        height: self.surface_config.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.surface_config.format,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = texture.create_view(&Default::default());
                CaptureTarget {
                    texture,
                    view,
                    multisampled_target: None,
                    initialized: false,
                    parent_domain: None,
                    color_resolve: super::ColorResolve::default(),
                }
            });
        if let Some(domain) = &mut parent {
            // Preserve dedicated samples across an alternating sequence of
            // first-child and later-sibling captures of the same size.
            domain.uses_surface_color &= scratch.multisampled_target.is_none();
            if domain.uses_surface_color {
                scratch.multisampled_target = self.multisampled_target.take();
            }
        }
        scratch.parent_domain = parent;
        if self.sample_count > 1 && scratch.multisampled_target.is_none() {
            if let Some(diagnostics) = &mut self.memory_diagnostics {
                diagnostics.scratch_allocations += 1;
            }
            scratch.multisampled_target = Some(create_multisampled_framebuffer(
                &self.device,
                &scratch.texture,
                self.sample_count,
                &self.attachment_uses,
            ));
        }
        self.retained_surfaces.as_mut().unwrap().stack.push(scratch);
        let load = self.take_color_load_op();
        let view = self.current_color_write_view();
        // Keep clears, retained paint, copies, and composition in submission order
        // without consuming one unsubmitted Metal command buffer per capture.
        let mut encoder = self.take_retained_encoder();
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Clear capture scratch"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.retained_encoder = Some(encoder);
    }

    pub(crate) fn end_capture(&mut self, key: CaptureKey, signature: u64, bounds: ScissorRect) {
        let rect = physical_scissor_rect(
            Some(bounds),
            self.globals.dpr,
            self.globals.origin,
            self.surface_config.width,
            self.surface_config.height,
        )
        .expect("visible group bounds");
        self.end_capture_rect(key, signature, rect);
    }

    /// Use an exact physical rectangle when an effect has already aligned its coarse pixel grid.
    pub(crate) fn end_capture_rect(
        &mut self,
        key: CaptureKey,
        signature: u64,
        rect: (u32, u32, u32, u32),
    ) {
        let mut encoder = self.take_retained_encoder();
        let surfaces = self.retained_surfaces.as_mut().unwrap();
        let mut scratch = surfaces.stack.pop().unwrap();
        // Capture is the consumer boundary for opacity, mask, and effect
        // sources. Resolve the popped child, not the newly exposed parent.
        scratch.resolve_color(&mut encoder);
        let current_size = surfaces
            .groups
            .get(&key)
            .map(|g| (g.texture.width(), g.texture.height()));
        let size = capture_texture_size(
            key,
            current_size,
            (rect.2, rect.3),
            (self.surface_config.width, self.surface_config.height),
        );
        #[cfg(feature = "3d")]
        let size = if matches!(
            key,
            CaptureKey::SpatialGroup(..)
                | CaptureKey::SpatialOpacity(..)
                | CaptureKey::SpatialVisibility(..)
        ) {
            let previous = current_size.unwrap_or_default();
            (
                rect.2
                    .next_multiple_of(64)
                    .max(previous.0)
                    .min(self.surface_config.width),
                rect.3
                    .next_multiple_of(64)
                    .max(previous.1)
                    .min(self.surface_config.height),
            )
        } else {
            size
        };
        #[cfg(feature = "shaders")]
        let size = if matches!(key, CaptureKey::EffectSource(_)) {
            super::effects::storage_capacity(
                [rect.2, rect.3],
                current_size.map(|(w, h)| [w, h]),
                self.device.limits().max_texture_dimension_2d,
            )
            .into()
        } else {
            size
        };
        // Moving a capture changes its copy/composite origin, not its storage size.
        if current_size != Some(size) {
            if let Some(diagnostics) = &mut self.memory_diagnostics {
                diagnostics.capture_allocations += 1;
                diagnostics.capture_replacements += u64::from(surfaces.groups.contains_key(&key));
            }
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&format!("Retained subtree {key:?}")),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.surface_config.format,
                usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Retained subtree sampling"),
                layout: &surfaces.resources.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&surfaces.resources.sampler),
                    },
                ],
            });
            let vertices = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Retained subtree quad"),
                    contents: bytemuck::cast_slice(&[Vertex::zeroed(); 6]),
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                });
            surfaces.groups.insert(
                key,
                CachedGroup {
                    presentation_label: format!("Present opacity group {key:?}"),
                    signature,
                    domain_size: (self.surface_config.width, self.surface_config.height),
                    globals: self.globals,
                    rect,
                    texture,
                    bind_group,
                    vertices,
                },
            );
        }
        let group = surfaces.groups.get_mut(&key).unwrap();
        group.rect = rect;
        group.signature = signature;
        group.domain_size = (self.surface_config.width, self.surface_config.height);
        group.globals = self.globals;
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &scratch.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: rect.0,
                    y: rect.1,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            group.texture.as_image_copy(),
            wgpu::Extent3d {
                width: rect.2,
                height: rect.3,
                depth_or_array_layers: 1,
            },
        );
        scratch.initialized = false;
        let parent = scratch.parent_domain.take();
        if parent
            .as_ref()
            .is_some_and(|domain| domain.uses_surface_color)
        {
            debug_assert!(self.pending_clear && surfaces.stack.is_empty());
            debug_assert!(self.multisampled_target.get().is_none());
            self.multisampled_target = scratch.multisampled_target.take().unwrap().into();
        }
        surfaces.scratch.push(scratch);
        self.retained_encoder = Some(encoder);
        if let Some(mut parent) = parent {
            let size = (self.surface_config.width, self.surface_config.height);
            std::mem::swap(&mut self.stencil_renderer, &mut parent.stencil);
            self.retained_surfaces
                .as_mut()
                .unwrap()
                .stencils
                .push((size, parent.stencil));
            self.globals = parent.globals;
            (self.surface_config.width, self.surface_config.height) = parent.size;
            self.stage_bounded_capture_globals(false);
        }
    }

    pub(crate) fn draw_capture(&mut self, key: CaptureKey, opacity: f32) {
        self.draw_capture_blend(key, opacity, CaptureBlend::SourceOver);
    }

    // Presence states are mutually exclusive complete scene views. Their
    // premultiplied colors/alphas sum; source-over would attenuate the backdrop twice.
    #[cfg(feature = "3d")]
    pub(crate) fn draw_capture_weighted(&mut self, key: CaptureKey, weight: f32, first: bool) {
        self.draw_capture_blend(
            key,
            weight,
            if first {
                CaptureBlend::Replace
            } else {
                CaptureBlend::Add
            },
        );
    }

    fn draw_capture_blend(&mut self, key: CaptureKey, opacity: f32, mode: CaptureBlend) {
        let load = self.take_color_load_op();
        self.ensure_active_frame();
        let mut targets = vec![(self.current_color_write_view(), load)];
        if self.should_render_capture_target() {
            self.ensure_capture_target();
            let load = self.take_capture_color_load_op(load);
            let target = self.capture_target.as_ref().unwrap();
            targets.push((target.color_write_view().clone(), load));
        }
        let mut encoder = self.take_retained_encoder();
        let surfaces = self.retained_surfaces.as_ref().unwrap();
        let group = &surfaces.groups[&key];
        let (_, _, w, h) = group.rect;
        let rect = group.logical_rect();
        let left = (rect[0] - self.globals.origin[0]) / self.globals.resolution[0] * 2.0 - 1.0;
        let right = left + rect[2] / self.globals.resolution[0] * 2.0;
        let top = 1.0 - (rect[1] - self.globals.origin[1]) / self.globals.resolution[1] * 2.0;
        let bottom = top - rect[3] / self.globals.resolution[1] * 2.0;
        let u = w as f32 / group.texture.width() as f32;
        let v = h as f32 / group.texture.height() as f32;
        let vertices = [
            (left, top, 0., 0.),
            (left, bottom, 0., v),
            (right, top, u, 0.),
            (right, top, u, 0.),
            (left, bottom, 0., v),
            (right, bottom, u, v),
        ]
        .map(|(x, y, u, v)| Vertex {
            position: [x, y],
            uv: [u, v],
            opacity,
        });
        write_staged_buffer(
            &mut self.staging_belt,
            &mut encoder,
            &group.vertices,
            bytemuck::cast_slice(&vertices),
        );
        self.staging_belt_pending_recall = true;
        self.needs_device_poll = true;
        for (view, load) in &targets {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(&group.presentation_label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: *load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let pipeline = match mode {
                CaptureBlend::SourceOver => &surfaces.resources.pipeline,
                #[cfg(feature = "3d")]
                CaptureBlend::Replace => &surfaces.resources.replacement_pipeline,
                #[cfg(feature = "3d")]
                CaptureBlend::Add => &surfaces.resources.additive_pipeline,
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group.bind_group, &[]);
            pass.set_vertex_buffer(0, group.vertices.slice(..));
            pass.draw(0..6, 0..1);
        }
        self.retained_encoder = Some(encoder);
    }
}

#[cfg(test)]
impl RenderBackend<'_> {
    pub(crate) fn has_capture_resources_for_test(&self) -> bool {
        self.retained_surfaces.is_some()
    }

    pub(crate) fn capture_attachments_for_test(&self) -> (bool, bool) {
        let surfaces = self.retained_surfaces.as_ref().unwrap();
        (
            surfaces
                .scratch
                .iter()
                .any(|s| s.multisampled_target.is_some()),
            surfaces.stencils.iter().any(|(_, s)| s.has_attachment()),
        )
    }

    pub(crate) fn capture_scratch_sizes_for_test(&self) -> Vec<[u32; 2]> {
        self.retained_surfaces.as_ref().map_or_else(Vec::new, |s| {
            s.scratch
                .iter()
                .map(|t| [t.texture.width(), t.texture.height()])
                .collect()
        })
    }

    pub(crate) fn alpha_source_has_working_storage(&self) -> bool {
        self.retained_surfaces
            .as_ref()
            .is_some_and(|s| !s.scratch.is_empty())
    }

    #[cfg(feature = "3d")]
    pub(crate) fn spatial_fade_capture_count(&self) -> usize {
        self.retained_surfaces.as_ref().map_or(0, |s| {
            s.groups
                .keys()
                .filter(|key| matches!(key, CaptureKey::SpatialVisibility(..)))
                .count()
        })
    }

    pub(crate) fn capture_texture_for_test(&self, key: CaptureKey) -> Texture {
        self.retained_surfaces.as_ref().unwrap().groups[&key]
            .texture
            .clone()
    }

    pub(crate) fn alpha_capture_count(&self) -> usize {
        self.retained_surfaces.as_ref().map_or(0, |s| {
            s.groups
                .keys()
                .filter(|key| match key {
                    CaptureKey::Alpha(_) => true,
                    #[cfg(feature = "shaders")]
                    CaptureKey::EffectSource(_) => true,
                    _ => false,
                })
                .count()
        })
    }
}

#[cfg(test)]
mod capacity_tests {
    use super::*;

    #[test]
    fn opacity_capacity_reuses_jitter_and_reclaims_aspect_changes() {
        let key = CaptureKey::Opacity(1, 2);
        let domain = (1024, 768);
        let first = capture_texture_size(key, None, (256, 128), domain);
        assert_eq!(first, (288, 144));
        for required in [(257, 129), (260, 132), (240, 120), (256, 128)] {
            assert_eq!(
                capture_texture_size(key, Some(first), required, domain),
                first
            );
        }
        let mut current = Some(first);
        for required in [(800, 16), (16, 700), (800, 16), (64, 64), (8, 8), (1, 1)] {
            let capacity = capture_texture_size(key, current, required, domain);
            assert!(capacity.0 >= required.0 && capacity.1 >= required.1);
            assert!(capacity.0 <= domain.0 && capacity.1 <= domain.1);
            assert!(
                u64::from(capacity.0) * u64::from(capacity.1)
                    <= 2 * u64::from(required.0) * u64::from(required.1)
            );
            current = Some(capacity);
        }
        assert_eq!(
            current,
            Some((1, 1)),
            "substantial shrink releases capacity"
        );
        assert_eq!(capture_texture_size(key, None, domain, domain), domain);
    }

    #[test]
    fn non_opacity_capture_base_size_is_exact() {
        let mut keys = vec![CaptureKey::Alpha(7)];
        #[cfg(feature = "shaders")]
        keys.push(CaptureKey::EffectSource(9));
        for key in keys.drain(..) {
            for required in [(63, 25), (64, 24), (1, 1)] {
                assert_eq!(
                    capture_texture_size(key, Some((128, 128)), required, (512, 512)),
                    required
                );
            }
        }
    }
}
