#[cfg(feature = "3d")]
pub(crate) const STENCIL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
#[cfg(not(feature = "3d"))]
pub(crate) const STENCIL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Stencil8;
#[cfg(feature = "3d")]
pub(crate) mod opaque_depth;
#[cfg(feature = "3d")]
pub(crate) mod solid;

// The selected transform ABI must match data::GpuTransform and transform_pages.
#[cfg(feature = "3d")]
const TRANSFORM_SHADER: &str = include_str!("transform_3d.wgsl");
#[cfg(not(feature = "3d"))]
const TRANSFORM_SHADER: &str = include_str!("transform_2d.wgsl");
#[cfg(test)]
fn geometry_shader_source(capacity: VectorUniformCapacity) -> String {
    geometry_shader_source_with_depth(capacity, false)
}
fn geometry_shader_source_with_depth(capacity: VectorUniformCapacity, depth: bool) -> String {
    let depth_shader = if depth {
        include_str!("opaque_depth.wgsl")
    } else {
        "fn vector_depth(h: vec4<f32>) -> f32 { return 0.0; }\n@fragment fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> { return shade_vector(in); }"
    };
    let constants = format!(
        "const VECTOR_TABLE_CAPACITY: u32 = {}u;\nconst VECTOR_PRIMITIVES_PER_BANK: u32 = {}u;\nconst VECTOR_MATERIALS_PER_BANK: u32 = {}u;",
        capacity.entries(),
        capacity.entries() / 2,
        capacity.entries() / 2,
    );
    [
        constants.as_str(),
        depth_shader,
        TRANSFORM_SHADER,
        include_str!("scene_lighting.wgsl"),
        include_str!("lighting.wgsl"),
        include_str!("radial_gradient.wgsl"),
        include_str!("gradient_stops.wgsl"),
        include_str!("geometry.wgsl"),
    ]
    .join("\n")
}
fn stencil_shader_source() -> String {
    [TRANSFORM_SHADER, include_str!("stencil.wgsl")].join("\n")
}

#[cfg(any(target_arch = "wasm32", test))]
mod browser_canvas;

/// Emit opt-in browser surface lifecycle diagnostics. First submission is
/// recorded once per installed content revision, not once per animated frame.
/// It does not imply that asynchronous images have finished loading.
#[cfg(target_arch = "wasm32")]
pub fn record_browser_surface_event(canvas: &web_sys::HtmlCanvasElement, event: &str) {
    if event == "first-submit" {
        let Some(revision) = canvas.get_attribute("data-surface-content-revision") else {
            return;
        };
        if canvas
            .get_attribute("data-surface-submitted-revision")
            .as_ref()
            == Some(&revision)
        {
            return;
        }
        let _ = canvas.set_attribute("data-surface-submitted-revision", &revision);
    }
    // Readiness is part of scheduling, independent of optional diagnostics.
    if canvas.get_attribute("data-surface-trace").as_deref() != Some("1") {
        return;
    }
    let _ = canvas.set_attribute("data-surface-event", event);
    let timestamp_attribute = match event {
        "first-submit" => Some("data-surface-submitted-at"),
        "initialization-start" => Some("data-surface-init-started-at"),
        "initialization-complete" => Some("data-surface-init-completed-at"),
        _ => None,
    };
    if let Some(attribute) = timestamp_attribute {
        let _ = canvas.set_attribute(attribute, &js_sys::Date::now().to_string());
    }
    let options = web_sys::EventInit::new();
    options.set_bubbles(true);
    if let Ok(event) = web_sys::Event::new_with_event_init_dict("pax-surface-trace", &options) {
        let _ = canvas.dispatch_event(&event);
    }
}
mod buffer_accounting;
pub(crate) mod capture;
#[cfg(feature = "shaders")]
mod effect_cells;
#[cfg(feature = "shaders")]
mod effects;
use anyhow::{anyhow, Context};
use bytemuck::Pod;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
#[cfg(any(target_os = "ios", target_os = "macos"))]
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use lyon::lyon_tessellation::VertexBuffers;
use wgpu::{
    util::DeviceExt, BindGroup, BindGroupLayout, BufferUsages, CommandBuffer, CompositeAlphaMode,
    Device, IndexFormat, PresentMode, RenderPipeline, SurfaceConfiguration, SurfaceTexture,
    Texture, TextureFormat, TextureFormatFeatureFlags, TextureUsages, TextureView,
};

pub(crate) mod alpha_mask;
mod attachments;
mod color_resolve;
use color_resolve::ColorResolve;
mod frame_pacing;
pub use attachments::CommandBatch;
use attachments::{Attachment, AttachmentUses, SurfaceSampleCache, SurfaceSamples};
pub use frame_pacing::RenderFrame;
pub mod data;
mod gpu_resources;
pub(crate) mod mesh_paint;
mod ordered_uploads;
pub mod stencil;
mod texture;
mod transform_pages;
use ordered_uploads::OrderedUploads;
use transform_pages::{transform_runs, TransformPages, TransformRun, TRANSFORMS_PER_PAGE};

#[cfg(all(test, target_os = "macos"))]
mod retained_clip_tests;

#[cfg(all(test, target_os = "macos"))]
mod color_resolve_tests;

#[cfg(all(test, target_os = "macos"))]
mod shared_texture_tests;

pub(crate) use texture::CachedTextureResource;

use data::{GpuGlobals, GpuPrimitive, GpuSceneLighting, GpuVertex};

use crate::{
    render_backend::texture::{
        corners_to_texture_vertices, ImageTextureCache, RetainedImageResource,
        TexturePipelineResources, TextureRenderer,
    },
    Box2D, Transform2D,
};

use self::{
    data::{GpuColor, GpuGradient, GpuMaterial, GpuTransform},
    gpu_resources::create_multisampled_framebuffer,
    stencil::{StencilPipelineResources, StencilRenderer},
};

const TRANSPARENT_CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

const OPAQUE_FALLBACK_CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};
const STAGING_BELT_CHUNK_SIZE: wgpu::BufferAddress = 256 * 1024;

#[cfg(target_os = "windows")]
struct BackendInitTiming {
    id: usize,
    started: std::time::Instant,
    last: std::time::Instant,
    stages: Vec<(&'static str, f64)>,
}

#[cfg(target_os = "windows")]
impl BackendInitTiming {
    fn new() -> Option<Self> {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var("PAX_WINDOWS_TIMINGS").as_deref() == Ok("1")) {
            return None;
        }
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if id >= 64 {
            return None;
        }
        let started = std::time::Instant::now();
        Some(Self {
            id,
            started,
            last: started,
            stages: Vec::with_capacity(9),
        })
    }

    fn mark(&mut self, stage: &'static str) {
        let now = std::time::Instant::now();
        self.stages
            .push((stage, now.duration_since(self.last).as_secs_f64() * 1000.0));
        self.last = now;
    }
}

#[cfg(target_os = "windows")]
impl Drop for BackendInitTiming {
    fn drop(&mut self) {
        // Emit after construction so log I/O is not charged to the next stage.
        eprintln!(
            "windows_backend_init id={} total_ms={:.3} stages={:?}",
            self.id,
            self.started.elapsed().as_secs_f64() * 1000.0,
            self.stages
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct VectorPipelineKey {
    format: TextureFormat,
    sample_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum VectorPass {
    ColorOnly,
    Stencil,
    DepthStencil,
}

/// GPU device, pipelines, and a weak index of resident image textures shared by sibling surfaces.
pub struct GpuContext {
    // Keep the instance alive even for integrations that only create offscreen targets.
    #[cfg_attr(
        not(any(target_os = "macos", target_os = "ios", target_arch = "wasm32")),
        allow(dead_code)
    )]
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    backend: wgpu::Backend,
    device: wgpu::Device,
    queue: wgpu::Queue,
    max_surface_dimension: u32,
    primitive_bind_group_layout: BindGroupLayout,
    #[cfg(feature = "3d")]
    opaque_primitive_layout: BindGroupLayout,
    #[cfg(feature = "3d")]
    sample_locations: RefCell<HashMap<u32, wgpu::Buffer>>,
    alpha_mask_layout: BindGroupLayout,
    mesh_paint_layout: BindGroupLayout,
    transform_layout: BindGroupLayout,
    vector_pipelines: RefCell<
        HashMap<(VectorPipelineKey, VectorUniformCapacity, VectorPass), Rc<RenderPipeline>>,
    >,
    texture_pipelines: RefCell<HashMap<VectorPipelineKey, TexturePipelineResources>>,
    image_textures: RefCell<ImageTextureCache>,
    surface_samples: SurfaceSampleCache,
    stencil_pipelines: RefCell<HashMap<VectorPipelineKey, StencilPipelineResources>>,
    capture_pipelines: RefCell<HashMap<VectorPipelineKey, Rc<capture::PipelineResources>>>,
    #[cfg(feature = "shaders")]
    effect_compositions: RefCell<HashMap<VectorPipelineKey, Rc<effects::CompositionResources>>>,
    #[cfg(feature = "3d")]
    solid_pipelines: RefCell<HashMap<VectorPipelineKey, Rc<solid::PipelineResources>>>,
    #[cfg(feature = "shaders")]
    effect_passes: std::cell::OnceCell<effects::PassPipelines>,
    alpha_mask_resources: Rc<alpha_mask::AlphaMaskResources>,
    mesh_pipeline_resources: Rc<mesh_paint::MeshPipelineResources>,
    empty_mesh_page: Rc<mesh_paint::PaintPage>,
    frame_pacing: frame_pacing::FramePacing,
    unfenced_submission: Cell<bool>,
}

pub type SharedGpuContext = Rc<GpuContext>;

fn memory_diagnostics_enabled() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| std::env::var("PAX_GPU_MEMORY_DIAGNOSTICS").as_deref() == Ok("1"))
    }
}

#[derive(Default)]
struct MemoryDiagnostics {
    id: u64,
    frames: u64,
    capture_allocations: u64,
    capture_replacements: u64,
    scratch_allocations: u64,
}

impl MemoryDiagnostics {
    fn new() -> Option<Self> {
        if !memory_diagnostics_enabled() {
            return None;
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Some(Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            ..Self::default()
        })
    }
}

#[derive(Default)]
struct TextureMemory {
    count: u64,
    bytes: u64,
}

#[cfg(test)]
mod memory_diagnostic_tests {
    use super::*;

    #[test]
    fn memory_accounting_counts_layers_samples_and_format_bytes() {
        let size = wgpu::Extent3d {
            width: 81,
            height: 49,
            depth_or_array_layers: 2,
        };
        assert_eq!(
            texture_storage_bytes(size, 1, TextureFormat::Bgra8Unorm),
            81 * 49 * 2 * 4
        );
        assert_eq!(
            texture_storage_bytes(size, 4, TextureFormat::Rgba16Float),
            81 * 49 * 2 * 4 * 8
        );
        let mask = wgpu::Extent3d {
            depth_or_array_layers: 1,
            ..size
        };
        assert_eq!(
            texture_storage_bytes(mask, 1, alpha_mask::FORMAT) * 3,
            81 * 49 * 3
        );
    }

    #[test]
    fn memory_accounting_rounds_compressed_blocks_and_uses_wide_arithmetic() {
        let partial = wgpu::Extent3d {
            width: 7,
            height: 5,
            depth_or_array_layers: 1,
        };
        assert_eq!(
            texture_storage_bytes(partial, 1, TextureFormat::Bc1RgbaUnorm),
            2 * 2 * 8
        );
        let large = wgpu::Extent3d {
            width: 16384,
            height: 16384,
            depth_or_array_layers: 2,
        };
        assert_eq!(
            texture_storage_bytes(large, 4, TextureFormat::Rgba16Float),
            17_179_869_184
        );
    }
}

// Logical texel storage only: excludes driver alignment, deferred frees,
// allocator capacity, and compositor-owned surfaces. Our render targets have one mip.
fn texture_storage_bytes(size: wgpu::Extent3d, samples: u32, format: TextureFormat) -> u64 {
    let (bw, bh) = format.block_dimensions();
    let bytes = match format {
        // Nominal packed storage. The combined aspect has no copy block size.
        TextureFormat::Depth24PlusStencil8 => 4,
        _ => format.block_copy_size(None).unwrap_or(0),
    };
    u64::from(size.width.div_ceil(bw))
        .saturating_mul(u64::from(size.height.div_ceil(bh)))
        .saturating_mul(u64::from(size.depth_or_array_layers))
        .saturating_mul(u64::from(samples))
        .saturating_mul(u64::from(bytes))
}

impl TextureMemory {
    fn add(&mut self, texture: &Texture) {
        self.count += 1;
        self.bytes +=
            texture_storage_bytes(texture.size(), texture.sample_count(), texture.format());
    }
}

impl GpuContext {
    async fn new(
        instance: wgpu::Instance,
        compatible_surface: &wgpu::Surface<'_>,
        _config: &RenderConfig,
    ) -> Result<SharedGpuContext, anyhow::Error> {
        log::info!("render backend: requesting GPU adapter");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: default_power_preference(),
                compatible_surface: Some(compatible_surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|error| anyhow!("GPU adapter request failed: {error}"))?;
        let adapter_info = adapter.get_info();
        log::info!(
            "render backend: using {:?} adapter \"{}\"",
            adapter_info.backend,
            adapter_info.name
        );
        // Keep wgpu's conservative downlevel browser preset as the common WebGPU baseline. The
        // preset name reflects its upstream compatibility tier; it does not enable a GL backend.
        #[cfg(target_arch = "wasm32")]
        let required_limits = Self::required_limits();
        #[cfg(not(target_arch = "wasm32"))]
        let required_limits = adapter.limits();
        #[cfg(test)]
        let required_limits = _config.required_limits.clone().unwrap_or(required_limits);
        log::info!("render backend: requesting GPU device");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: None,
                required_features: wgpu::Features::default(),
                required_limits,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .context("could not create the selected GPU device")?;
        Self::from_wgpu(instance, adapter, device, queue)
    }

    /// Established renderer baseline to request when creating a shared device.
    ///
    /// This includes storage-buffer support for gradients and mesh paints. A
    /// platform may request higher limits, including the adapter's full limits.
    pub fn required_limits() -> wgpu::Limits {
        wgpu::Limits {
            max_storage_buffers_per_shader_stage: 1,
            max_storage_buffer_binding_size: 128 * 1024 * 1024,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        }
    }

    /// Shares an existing WGPU device with a native compositor integration.
    ///
    /// All four handles must originate from the same instance and adapter, and
    /// the queue must belong to the device. Negotiate platform export extensions
    /// before calling this constructor and request at least `required_limits()`.
    /// Insufficient device limits return an error before creating GPU resources.
    /// External-memory sharing and synchronization remain the bridge's job.
    pub fn from_wgpu(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Result<SharedGpuContext, anyhow::Error> {
        let mut failures = Vec::new();
        Self::required_limits().check_limits_with_fail_fn(
            &device.limits(),
            false,
            |name, required, actual| {
                failures.push(format!("{name}: need {required}, device has {actual}"))
            },
        );
        if !failures.is_empty() {
            return Err(anyhow!(
                "GPU device does not meet the Pax renderer baseline: {}",
                failures.join(", ")
            ));
        }
        let max_surface_dimension = device.limits().max_texture_dimension_2d.max(1);
        log::info!(
            "render backend: max surface dimension {}",
            max_surface_dimension
        );
        let primitive_bind_group_layout = create_primitive_bind_group_layout(&device, false);
        #[cfg(feature = "3d")]
        let opaque_primitive_layout = create_primitive_bind_group_layout(&device, true);
        let alpha_mask_layout = alpha_mask::sampling_layout(&device);
        let mesh_paint_layout = mesh_paint::sampling_layout(&device);
        let transform_layout = transform_pages::layout(&device);
        let alpha_mask_resources = Rc::new(alpha_mask::AlphaMaskResources::new(
            &device,
            &queue,
            alpha_mask_layout.clone(),
            &mesh_paint_layout,
        ));
        let mesh_pipeline_resources = Rc::new(mesh_paint::MeshPipelineResources::new(&device));
        let empty_mesh_page = Rc::new(mesh_paint::PaintPage::new(
            &device,
            &mesh_paint_layout,
            [1, 1, 1],
        ));
        let image_textures = ImageTextureCache::new(
            adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::VIEW_FORMATS),
        );
        let backend = adapter.get_info().backend;

        Ok(Rc::new(Self {
            instance,
            adapter,
            backend,
            device,
            queue,
            max_surface_dimension,
            primitive_bind_group_layout,
            #[cfg(feature = "3d")]
            opaque_primitive_layout,
            #[cfg(feature = "3d")]
            sample_locations: RefCell::new(HashMap::new()),
            alpha_mask_layout,
            mesh_paint_layout,
            transform_layout,
            vector_pipelines: RefCell::new(HashMap::new()),
            texture_pipelines: RefCell::new(HashMap::new()),
            image_textures: RefCell::new(image_textures),
            surface_samples: SurfaceSampleCache::default(),
            stencil_pipelines: RefCell::new(HashMap::new()),
            capture_pipelines: RefCell::new(HashMap::new()),
            #[cfg(feature = "shaders")]
            effect_compositions: RefCell::new(HashMap::new()),
            #[cfg(feature = "3d")]
            solid_pipelines: RefCell::new(HashMap::new()),
            #[cfg(feature = "shaders")]
            effect_passes: Default::default(),
            alpha_mask_resources,
            mesh_pipeline_resources,
            empty_mesh_page,
            frame_pacing: Default::default(),
            unfenced_submission: Cell::new(false),
        }))
    }

    fn vector_pipeline(&self, format: TextureFormat, sample_count: u32) -> Rc<RenderPipeline> {
        self.vector_pipeline_for(format, sample_count, VectorUniformCapacity::Full)
    }

    fn vector_pipeline_for(
        &self,
        format: TextureFormat,
        sample_count: u32,
        capacity: VectorUniformCapacity,
    ) -> Rc<RenderPipeline> {
        self.vector_pipeline_for_pass(format, sample_count, capacity, VectorPass::Stencil)
    }

    fn vector_pipeline_for_pass(
        &self,
        format: TextureFormat,
        sample_count: u32,
        capacity: VectorUniformCapacity,
        pass: VectorPass,
    ) -> Rc<RenderPipeline> {
        let key = (
            VectorPipelineKey {
                format,
                sample_count,
            },
            capacity,
            pass,
        );
        if let Some(pipeline) = self.vector_pipelines.borrow().get(&key) {
            return Rc::clone(pipeline);
        }

        let layout = &self.primitive_bind_group_layout;
        #[cfg(feature = "3d")]
        let layout = if pass == VectorPass::DepthStencil {
            &self.opaque_primitive_layout
        } else {
            layout
        };
        let pipeline = Rc::new(RenderBackend::create_pipeline(
            &self.device,
            format,
            sample_count,
            layout,
            &self.alpha_mask_layout,
            &self.mesh_paint_layout,
            &self.transform_layout,
            capacity,
            pass,
        ));
        self.vector_pipelines
            .borrow_mut()
            .insert(key, Rc::clone(&pipeline));
        pipeline
    }

    fn texture_pipeline_resources(
        &self,
        format: TextureFormat,
        sample_count: u32,
    ) -> TexturePipelineResources {
        let key = VectorPipelineKey {
            format,
            sample_count,
        };
        if let Some(resources) = self.texture_pipelines.borrow().get(&key) {
            return resources.clone();
        }

        let resources = TextureRenderer::create_pipeline_resources(
            &self.device,
            format,
            sample_count,
            &self.alpha_mask_layout,
        );
        self.texture_pipelines
            .borrow_mut()
            .insert(key, resources.clone());
        resources
    }

    fn stencil_pipeline_resources(
        &self,
        format: TextureFormat,
        sample_count: u32,
    ) -> StencilPipelineResources {
        let key = VectorPipelineKey {
            format,
            sample_count,
        };
        if let Some(resources) = self.stencil_pipelines.borrow().get(&key) {
            return resources.clone();
        }

        let resources =
            StencilRenderer::create_pipeline_resources(&self.device, sample_count, format);
        self.stencil_pipelines
            .borrow_mut()
            .insert(key, resources.clone());
        resources
    }

    fn capture_pipeline_resources(&self, key: VectorPipelineKey) -> Rc<capture::PipelineResources> {
        if let Some(resources) = self.capture_pipelines.borrow().get(&key) {
            return Rc::clone(resources);
        }
        let resources = Rc::new(capture::PipelineResources::new(&self.device, key));
        self.capture_pipelines
            .borrow_mut()
            .insert(key, Rc::clone(&resources));
        resources
    }

    #[cfg(feature = "shaders")]
    fn effect_composition_resources(
        &self,
        key: VectorPipelineKey,
    ) -> Rc<effects::CompositionResources> {
        if let Some(resources) = self.effect_compositions.borrow().get(&key) {
            return Rc::clone(resources);
        }
        let resources = Rc::new(effects::CompositionResources::new(self, key));
        self.effect_compositions
            .borrow_mut()
            .insert(key, Rc::clone(&resources));
        resources
    }

    #[cfg(feature = "3d")]
    fn solid_pipeline_resources(&self, key: VectorPipelineKey) -> Rc<solid::PipelineResources> {
        if let Some(resources) = self.solid_pipelines.borrow().get(&key) {
            return Rc::clone(resources);
        }
        let resources = Rc::new(solid::PipelineResources::new(
            &self.device,
            key.format,
            key.sample_count,
        ));
        self.solid_pipelines
            .borrow_mut()
            .insert(key, Rc::clone(&resources));
        resources
    }

    /// Prime opaque solids for surface formats and sample counts already seen on this context.
    /// True means at least one key has a host handle. GPU compilation can still be pending.
    #[doc(hidden)]
    pub fn warm_solid_pipelines(&self) -> bool {
        #[cfg(feature = "3d")]
        {
            let keys: Vec<_> = self.stencil_pipelines.borrow().keys().copied().collect();
            if keys.is_empty() {
                return false;
            }
            for key in keys {
                self.solid_pipeline_resources(key);
            }
            true
        }
        #[cfg(not(feature = "3d"))]
        false
    }

    pub(crate) fn submit_command_buffers(&self, command_buffers: CommandBatch) {
        command_buffers.submit(&self.queue);
        // An empty submit can still flush queued texture/buffer uploads.
        self.unfenced_submission.set(true);
    }

    /// Whether another rendering turn can start without building a GPU backlog.
    /// Native devices need a nonblocking poll to deliver completion callbacks;
    /// WebGPU delivers them through the browser's event loop.
    pub fn render_queue_ready(&self, frame: RenderFrame) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.frame_pacing.ready(frame)
    }

    /// Last submission covered by a rendering-turn fence on this device.
    #[doc(hidden)]
    pub fn fenced_submission(&self) -> u64 {
        self.frame_pacing.submission_serial()
    }

    /// Whether the queue acknowledged all work through a captured fence.
    #[doc(hidden)]
    pub fn completed_through(&self, serial: u64) -> bool {
        self.frame_pacing.completed_through(serial)
    }

    #[cfg(target_arch = "wasm32")]
    #[doc(hidden)]
    pub fn wait_for_submission(
        &self,
        serial: u64,
    ) -> impl std::future::Future<Output = bool> + 'static {
        self.frame_pacing.wait_for(serial)
    }

    /// Fence all submissions made by the admitted rendering turn on this device.
    /// Empty turns consume no allowance. Completion never waits on the host thread.
    pub fn finish_render_turn(&self, frame: RenderFrame) {
        self.fence_pending_submissions(frame);
    }

    /// Request completion through the most recent submission. Further submissions
    /// in the same frame extend its fence without consuming another frame slot.
    #[doc(hidden)]
    pub fn fence_pending_submissions(&self, frame: RenderFrame) {
        if self.unfenced_submission.replace(false) {
            let completion = self.frame_pacing.submitted(frame);
            self.queue
                .on_submitted_work_done(move || completion.complete());
        }
    }
}

fn surface_clear_color(alpha_mode: CompositeAlphaMode) -> wgpu::Color {
    if alpha_mode == CompositeAlphaMode::Opaque {
        // Opaque browser fallbacks expose the clear RGB directly; keep the old white default there.
        OPAQUE_FALLBACK_CLEAR_COLOR
    } else {
        // Alpha-capable surfaces must clear to transparent black so translucent geometry does not
        // accumulate white RGB in otherwise-transparent tile regions.
        TRANSPARENT_CLEAR_COLOR
    }
}

fn default_power_preference() -> wgpu::PowerPreference {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        wgpu::PowerPreference::HighPerformance
    }

    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    {
        wgpu::PowerPreference::LowPower
    }
}

/// GPU resource sizing and initial surface configuration.
pub struct RenderConfig {
    #[cfg(test)]
    required_limits: Option<wgpu::Limits>,
    #[cfg(test)]
    force_full_vector_uniforms: bool,
    pub debug: bool,
    index_buffer_size: u64,
    vertex_buffer_size: u64,
    primitive_buffer_size: u64,
    colors_buffer_size: u64,
    gradients_buffer_size: u64,
    materials_buffer_size: u64,
    transforms_buffer_size: u64,
    clip_transforms_buffer_size: u64,
    pub initial_width: u32,
    pub initial_height: u32,
    pub initial_dpr: [f32; 2],
    prefer_browser_premultiplied_alpha: bool,
    multisampling: bool,
    reduce_attachment_memory: bool,
}

pub(crate) const MAX_BATCH_PRIMITIVES: usize = 512;
pub(crate) const MAX_BATCH_COLORS: usize = 512;
pub(crate) const MAX_BATCH_GRADIENTS: usize = 64;
pub(crate) const MAX_BATCH_MATERIALS: usize = 512;
pub(crate) const MAX_BATCH_TRANSFORMS: usize = TRANSFORMS_PER_PAGE;

// Small retained draws should not allocate three 512-entry tables. Two shader
// variants bound pipeline proliferation while preserving the existing batch and
// GPU limits. Primitive and material banks stay aligned to 256-byte uniform offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum VectorUniformCapacity {
    Compact,
    Full,
}

impl VectorUniformCapacity {
    fn for_counts(primitives: usize, colors: usize, materials: usize) -> Self {
        if primitives.max(colors).max(materials) <= Self::Compact.entries() {
            Self::Compact
        } else {
            Self::Full
        }
    }

    fn entries(self) -> usize {
        match self {
            Self::Compact => 32,
            Self::Full => MAX_BATCH_PRIMITIVES,
        }
    }

    fn primitive_bank_bytes(self) -> u64 {
        (self.entries() / 2 * std::mem::size_of::<GpuPrimitive>()) as u64
    }

    fn material_bank_bytes(self) -> u64 {
        (self.entries() / 2 * std::mem::size_of::<GpuMaterial>()) as u64
    }
}

impl RenderConfig {
    /// Construct default buffer capacities for an initial surface size.
    pub fn new(_debug: bool, width: u32, height: u32, dpr: [f32; 2]) -> Self {
        Self {
            #[cfg(test)]
            required_limits: None,
            #[cfg(test)]
            force_full_vector_uniforms: false,
            debug: false,
            index_buffer_size: 2 << 12,
            vertex_buffer_size: 2 << 12,
            primitive_buffer_size: MAX_BATCH_PRIMITIVES as u64,
            colors_buffer_size: MAX_BATCH_COLORS as u64,
            gradients_buffer_size: MAX_BATCH_GRADIENTS as u64,
            materials_buffer_size: MAX_BATCH_MATERIALS as u64,
            transforms_buffer_size: TRANSFORMS_PER_PAGE as u64,
            clip_transforms_buffer_size: TRANSFORMS_PER_PAGE as u64,
            initial_width: width,
            initial_height: height,
            initial_dpr: dpr,
            prefer_browser_premultiplied_alpha: false,
            multisampling: true,
            reduce_attachment_memory: false,
        }
    }

    /// Request premultiplied browser canvas alpha for WebGPU surfaces.
    ///
    /// wgpu's web backend currently reports only `Opaque` alpha in surface capabilities, but its
    /// configure path accepts `PreMultiplied` and maps it to `GPUCanvasAlphaMode::Premultiplied`.
    /// Pax needs that for transparent browser-owned scroller islands.
    pub fn with_browser_premultiplied_alpha(mut self, enabled: bool) -> Self {
        self.prefer_browser_premultiplied_alpha = enabled;
        self
    }

    /// Allow multisampled color and stencil attachments (the default). Disable
    /// on memory-constrained hosts to use one sample per pixel, including captures.
    pub fn with_multisampling(mut self, enabled: bool) -> Self {
        self.multisampling = enabled;
        self
    }

    /// Defer stencil for unclipped vectors and reuse color samples on full-size
    /// captures. A single-sample opacity group covering the entire target can
    /// draw directly into its cached texture. The additional color-only pipeline
    /// is compiled on first use.
    #[doc(hidden)]
    pub fn with_reduced_attachment_memory(mut self, enabled: bool) -> Self {
        self.reduce_attachment_memory = enabled;
        self
    }
}

#[cfg(target_arch = "wasm32")]
fn sync_browser_canvas_backing_size(canvas: &web_sys::HtmlCanvasElement, width: u32, height: u32) {
    if canvas.width() != width {
        canvas.set_width(width);
    }
    if canvas.height() != height {
        canvas.set_height(height);
    }
}

fn next_capacity(required: usize) -> u64 {
    required.max(1).next_power_of_two() as u64
}

// Each batch uploads the geometry it will draw, so unused capacity can stay unmapped.
fn create_batch_geometry_buffer<T>(
    device: &wgpu::Device,
    label: &str,
    capacity: u64,
    usage: BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: capacity * std::mem::size_of::<T>() as u64,
        usage: usage | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn write_staged_buffer(
    staging_belt: &mut OrderedUploads,
    encoder: &mut wgpu::CommandEncoder,
    buffer: &wgpu::Buffer,
    bytes: &[u8],
) {
    staging_belt.write(encoder, buffer, bytes);
}

fn physical_scissor_rect(
    scissor: Option<ScissorRect>,
    dpr: [f32; 2],
    origin: [f32; 2],
    surface_width: u32,
    surface_height: u32,
) -> Option<(u32, u32, u32, u32)> {
    let Some(scissor) = scissor else {
        return Some((0, 0, surface_width.max(1), surface_height.max(1)));
    };

    // Disjoint nested clips have inverted bounds. Reject empty intersections
    // before rounding outward, which can otherwise expose the gap or a pixel.
    if scissor.min_x >= scissor.max_x || scissor.min_y >= scissor.max_y {
        return None;
    }
    let scissor = ScissorRect {
        min_x: scissor.min_x - origin[0],
        min_y: scissor.min_y - origin[1],
        max_x: scissor.max_x - origin[0],
        max_y: scissor.max_y - origin[1],
    };
    let dpr_x = dpr[0].max(f32::EPSILON);
    let dpr_y = dpr[1].max(f32::EPSILON);
    let min_x = (scissor.min_x * dpr_x)
        .floor()
        .clamp(0.0, surface_width as f32) as u32;
    let min_y = (scissor.min_y * dpr_y)
        .floor()
        .clamp(0.0, surface_height as f32) as u32;
    let max_x = (scissor.max_x * dpr_x)
        .ceil()
        .clamp(0.0, surface_width as f32) as u32;
    let max_y = (scissor.max_y * dpr_y)
        .ceil()
        .clamp(0.0, surface_height as f32) as u32;
    let width = max_x.saturating_sub(min_x);
    let height = max_y.saturating_sub(min_y);
    if width == 0 || height == 0 {
        return None;
    }

    Some((min_x, min_y, width, height))
}

/// Low-level wgpu backend that owns surface, pipeline, and GPU buffers.
pub struct RenderBackend<'w> {
    context: SharedGpuContext,
    //configuration
    config: RenderConfig,
    pub(crate) globals: GpuGlobals,

    //gpu pipeline references
    device: wgpu::Device,
    queue: wgpu::Queue,
    staging_belt: OrderedUploads,
    surface_config: SurfaceConfiguration,
    max_surface_dimension: u32,
    pipeline: Rc<RenderPipeline>,
    compact_color_pipeline: OnceCell<Rc<RenderPipeline>>,
    full_color_pipeline: OnceCell<Rc<RenderPipeline>>,
    bind_group: BindGroup,

    //buffers
    mesh_rasterizer: mesh_paint::MeshRasterizer,
    empty_mesh_page: Rc<mesh_paint::PaintPage>,
    pub(crate) alpha_mesh_pages: HashMap<u32, Rc<mesh_paint::PaintPage>>,
    globals_buffer: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    primitive_buffer: wgpu::Buffer,
    transforms_buffer: wgpu::Buffer,
    scene_transforms: TransformPages,
    batch_transform_bind_group: BindGroup,
    colors_buffer: wgpu::Buffer,
    gradients_buffer: wgpu::Buffer,
    materials_buffer: wgpu::Buffer,
    lighting_buffer: wgpu::Buffer,

    index_count: u64,

    // plugins / extensions
    texture_renderer: TextureRenderer,
    #[cfg(feature = "3d")]
    solid_renderer: Option<solid::Renderer>,
    stencil_renderer: StencilRenderer,
    source_domain: Option<(GpuGlobals, u32, u32)>,
    #[cfg(test)]
    pub(crate) source_domain_entries: u64,
    pub(crate) alpha_masks: alpha_mask::AlphaMasks,
    multisampled_target: OnceCell<Attachment>,
    share_surface_samples: bool,
    shared_samples: Option<SurfaceSamples>,
    sample_count: u32,
    clear_color: wgpu::Color,
    active_frame: Option<ActiveFrame>,
    pub(crate) output_revision: u64,
    pub(crate) last_output_clear: bool,
    capture_target: Option<CaptureTarget>,
    #[cfg(feature = "shaders")]
    effects: Option<effects::Effects>,
    retained_surfaces: Option<capture::RetainedSurfaces>,
    pending_clear: bool,
    pending_command_buffers: Vec<CommandBuffer>,
    retained_encoder: Option<wgpu::CommandEncoder>,
    // Declared after commands/encoder so abandonment drops commands before leases.
    attachment_uses: AttachmentUses,
    staging_belt_pending_recall: bool,
    needs_device_poll: bool,
    pending_capture_ids: Vec<u32>,
    completed_captures: Arc<Mutex<HashMap<u32, CapturedFrame>>>,
    memory_diagnostics: Option<MemoryDiagnostics>,
    // Drop the surface after its commands/frames, and the canvas lease last.
    target: RenderTarget<'w>,
    #[cfg(target_arch = "wasm32")]
    browser_canvas: Option<browser_canvas::BrowserCanvasLease>,
    #[cfg(target_arch = "wasm32")]
    image_trace_pending: bool,
}

enum RenderTarget<'w> {
    Surface(wgpu::Surface<'w>),
    Texture(Option<Texture>),
}

impl RenderTarget<'_> {
    fn configure(&mut self, device: &Device, config: &SurfaceConfiguration) {
        match self {
            Self::Surface(surface) => surface.configure(device, config),
            Self::Texture(texture) => {
                *texture = Some(device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Pax compositor output"),
                    size: wgpu::Extent3d {
                        width: config.width,
                        height: config.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: config.format,
                    usage: config.usage,
                    view_formats: &[],
                }));
            }
        }
    }
}

struct ActiveFrame {
    view: TextureView,
    texture: Texture,
    surface: Option<SurfaceTexture>,
    color_resolve: ColorResolve,
    transparent_clear: Cell<bool>,
}

/// Outcome of releasing a retained tile's rendering attachments.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum SurfaceScratchRelease {
    /// Dropped the tile's ownership of its color or depth/stencil scratch.
    Released,
    /// The tile had no allocated surface scratch.
    AlreadyReleased,
    /// Finish the current draw and presentation before retrying.
    Busy,
}

struct CaptureTarget {
    color: Attachment,
    multisampled_target: Option<Attachment>,
    initialized: bool,
    parent_domain: Option<capture::CaptureDomain>,
    color_resolve: ColorResolve,
}

impl CaptureTarget {
    fn color_write_view(&self) -> &TextureView {
        self.color_resolve
            .write_view(self.color.view(), self.multisampled_target.as_ref())
    }

    fn resolve_color(&self, encoder: &mut wgpu::CommandEncoder) {
        self.color_resolve.encode(
            encoder,
            self.color.view(),
            self.multisampled_target.as_ref(),
        );
    }
}

#[derive(Clone)]
/// CPU-readable screenshot payload captured from a rendered frame.
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub(crate) struct SharedRetainedVectorResource {
    uniform_capacity: VectorUniformCapacity,
    cache_budget_bytes: u64,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    transform_runs: Vec<TransformRun>,
    vertex_capacity: usize,
    index_capacity: usize,
    primitive_capacity: usize,
    color_capacity: usize,
    gradient_capacity: usize,
    material_capacity: usize,
    _primitive_buffer: wgpu::Buffer,
    _colors_buffer: wgpu::Buffer,
    _gradients_buffer: wgpu::Buffer,
    _materials_buffer: wgpu::Buffer,
}

impl SharedRetainedVectorResource {
    pub(crate) fn cache_budget_bytes(&self) -> u64 {
        self.cache_budget_bytes
    }
}

pub(crate) struct RetainedVectorResource {
    pipeline: Rc<RenderPipeline>,
    bind_group: BindGroup,
    pub(crate) mesh_bind_group: Option<BindGroup>,
    shared: Rc<SharedRetainedVectorResource>,
}

impl RetainedVectorResource {
    pub(crate) fn shared(&self) -> &Rc<SharedRetainedVectorResource> {
        &self.shared
    }

    pub(crate) fn is_drawable(&self) -> bool {
        self.shared.index_count > 0
            && self.shared.vertex_capacity > 0
            && self.shared.index_capacity > 0
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct VectorResourceDirty {
    pub geometry: bool,
    pub primitives: bool,
    pub transforms: bool,
    pub fill: bool,
}

impl VectorResourceDirty {
    pub fn any(self) -> bool {
        self.geometry || self.primitives || self.transforms || self.fill
    }
}

pub(crate) enum RetainedDraw<'a> {
    #[cfg(feature = "3d")]
    Solid(&'a solid::Resource, u32),
    #[cfg(feature = "shaders")]
    Effect(u32),
    Vector(&'a RetainedVectorResource),
    #[cfg(feature = "3d")]
    OpaqueVector(&'a RetainedVectorResource, &'a opaque_depth::Resource),
    Image {
        texture: &'a CachedTextureResource,
        draw: &'a RetainedImageDraw,
    },
}

pub(crate) struct RetainedBatchRun<'a> {
    pub alpha_mask: Option<u32>,
    pub stencil_index: u32,
    pub scissor: Option<ScissorRect>,
    pub draws: Vec<RetainedDraw<'a>>,
}

pub(crate) struct RetainedBatchSegment<'a> {
    pub run: RetainedBatchRun<'a>,
    pub stencil_depth: u32,
    pub clips: Vec<stencil::SceneClipDraw<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScissorRect {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

pub(crate) struct PrimitiveBatch<'a> {
    pub buffers: CpuBuffers,
    pub segments: Vec<PrimitiveBatchSegment<'a>>,
}

pub(crate) struct PrimitiveBatchSegment<'a> {
    pub alpha_mask: Option<u32>,
    pub stencil_depth: u32,
    pub clips: Vec<stencil::SceneClipDraw<'a>>,
    pub scissor: Option<ScissorRect>,
    pub index_start: u32,
    pub index_count: u32,
}

struct PrimitiveBatchRenderPlan {
    alpha_mask: Option<u32>,
    stencil_sync: stencil::PreparedStencilSync,
    stencil_reference: u32,
    scissor: Option<(u32, u32, u32, u32)>,
    index_start: u32,
    index_count: u32,
}

// Two 12 KiB views preserve the 512-primitive batch without requiring a >16 KiB
// uniform binding. They share one allocation and add no padding or upload work.
fn primitive_binding(buffer: &wgpu::Buffer, bank: u64) -> wgpu::BindingResource<'_> {
    primitive_binding_for(buffer, bank, VectorUniformCapacity::Full)
}

fn primitive_binding_for(
    buffer: &wgpu::Buffer,
    bank: u64,
    capacity: VectorUniformCapacity,
) -> wgpu::BindingResource<'_> {
    let size = capacity.primitive_bank_bytes();
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: bank * size,
        size: wgpu::BufferSize::new(size),
    })
}

// Frosted response expands each material to 48 bytes. Keep 512 materials per
// batch using two aligned views within the browser's 16 KiB uniform limit.
fn material_binding(buffer: &wgpu::Buffer, bank: u64) -> wgpu::BindingResource<'_> {
    material_binding_for(buffer, bank, VectorUniformCapacity::Full)
}

fn material_binding_for(
    buffer: &wgpu::Buffer,
    bank: u64,
    capacity: VectorUniformCapacity,
) -> wgpu::BindingResource<'_> {
    let size = capacity.material_bank_bytes();
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: bank * size,
        size: wgpu::BufferSize::new(size),
    })
}

fn create_primitive_bind_group_layout(device: &Device, depth: bool) -> BindGroupLayout {
    let mut entries = vec![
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
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
    ];
    if depth {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 8,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 9,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        entries: &entries,
        label: Some("bind_group_layout"),
    })
}

pub(crate) struct RetainedImageDraw {
    pub resource: RetainedImageResource,
}

impl<'w> RenderBackend<'w> {
    fn rebuild_main_bind_group(&mut self) {
        self.bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &self.context.primitive_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.globals_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: primitive_binding(&self.primitive_buffer, 0),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: primitive_binding(&self.primitive_buffer, 1),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.colors_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.gradients_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: material_binding(&self.materials_buffer, 0),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: material_binding(&self.materials_buffer, 1),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.lighting_buffer.as_entire_binding(),
                },
            ],
            label: Some("bind_group"),
        });
    }

    fn resize_shared_buffers_if_needed(
        &mut self,
        required_indices: usize,
        required_vertices: usize,
        required_primitives: usize,
        required_transforms: usize,
        required_colors: usize,
        required_gradients: usize,
        required_materials: usize,
    ) {
        let mut rebind_main_group = false;

        if required_indices > self.config.index_buffer_size as usize {
            self.config.index_buffer_size = next_capacity(required_indices);
            self.index_buffer = create_batch_geometry_buffer::<u16>(
                &self.device,
                "Index Buffer",
                self.config.index_buffer_size,
                BufferUsages::INDEX,
            );
        }

        if required_vertices > self.config.vertex_buffer_size as usize {
            self.config.vertex_buffer_size = next_capacity(required_vertices);
            self.vertex_buffer = create_batch_geometry_buffer::<GpuVertex>(
                &self.device,
                "Vertex Buffer",
                self.config.vertex_buffer_size,
                BufferUsages::VERTEX,
            );
        }

        if required_primitives > self.config.primitive_buffer_size as usize {
            self.config.primitive_buffer_size = next_capacity(required_primitives);
            self.primitive_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Primitive Buffer"),
                size: self.config.primitive_buffer_size
                    * std::mem::size_of::<GpuPrimitive>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind_main_group = true;
        }

        assert!(
            required_transforms <= self.config.transforms_buffer_size as usize,
            "transient batch exceeds one transform page"
        );

        if required_colors > self.config.colors_buffer_size as usize {
            self.config.colors_buffer_size = next_capacity(required_colors);
            self.colors_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Colors Buffer"),
                size: self.config.colors_buffer_size * std::mem::size_of::<GpuColor>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind_main_group = true;
        }

        if required_gradients > self.config.gradients_buffer_size as usize {
            self.config.gradients_buffer_size = next_capacity(required_gradients);
            self.gradients_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Gradients Buffer"),
                size: self.config.gradients_buffer_size * std::mem::size_of::<GpuGradient>() as u64,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind_main_group = true;
        }

        if required_materials > self.config.materials_buffer_size as usize {
            self.config.materials_buffer_size = next_capacity(required_materials);
            self.materials_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Materials Buffer"),
                size: self.config.materials_buffer_size * std::mem::size_of::<GpuMaterial>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind_main_group = true;
        }

        if rebind_main_group {
            self.rebuild_main_bind_group();
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn to_canvas(
        canvas: web_sys::HtmlCanvasElement,
        config: RenderConfig,
    ) -> Result<Self, anyhow::Error> {
        let (backend, _) = Self::to_canvas_with_context(canvas, config, None).await?;
        Ok(backend)
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn to_canvas_with_context(
        canvas: web_sys::HtmlCanvasElement,
        config: RenderConfig,
        shared_context: Option<SharedGpuContext>,
    ) -> Result<(Self, SharedGpuContext), anyhow::Error> {
        let lease = browser_canvas::BrowserCanvasLease::acquire(
            canvas,
            config.initial_width,
            config.initial_height,
        )?;
        lease.resize(config.initial_width, config.initial_height);
        let (surface, context) = if let Some(context) = shared_context {
            (context.instance.create_surface(lease.target())?, context)
        } else {
            let instance = Self::new_browser_instance(config.debug);
            let surface = instance.create_surface(lease.target())?;
            let context = GpuContext::new(instance, &surface, &config).await?;
            (surface, context)
        };
        let mut capabilities = surface.get_capabilities(&context.adapter);
        if lease.canvas.get_attribute("data-pax-bitmap-front").as_deref() == Some("gpu-copy") {
            // wgpu's browser backend reports only RENDER_ATTACHMENT. WebGPU
            // also permits COPY_SRC on the canvas formats it exposes here.
            capabilities.usages |= TextureUsages::COPY_SRC;
        }
        let mut backend = Self::new_for_target(
            RenderTarget::Surface(surface),
            capabilities,
            Rc::clone(&context),
            config,
        )?;
        backend.browser_canvas = Some(lease.configured());
        Ok((backend, context))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn to_canvas(
        _canvas: web_sys::HtmlCanvasElement,
        _config: RenderConfig,
    ) -> Result<Self, anyhow::Error> {
        Err(anyhow!(
            "canvas surfaces are only supported on wasm32 targets"
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn to_canvas_with_context(
        _canvas: web_sys::HtmlCanvasElement,
        _config: RenderConfig,
        _shared_context: Option<SharedGpuContext>,
    ) -> Result<(Self, SharedGpuContext), anyhow::Error> {
        Err(anyhow!(
            "canvas surfaces are only supported on wasm32 targets"
        ))
    }

    #[cfg(any(target_os = "ios", target_os = "macos"))]
    pub async unsafe fn to_core_animation_layer(
        layer: *mut c_void,
        config: RenderConfig,
    ) -> Result<RenderBackend<'static>, anyhow::Error> {
        let (backend, _) =
            unsafe { Self::to_core_animation_layer_with_context(layer, config, None).await? };
        Ok(backend)
    }

    #[cfg(any(target_os = "ios", target_os = "macos"))]
    pub async unsafe fn to_core_animation_layer_with_context(
        layer: *mut c_void,
        config: RenderConfig,
        shared_context: Option<SharedGpuContext>,
    ) -> Result<(RenderBackend<'static>, SharedGpuContext), anyhow::Error> {
        if let Some(context) = shared_context {
            let surface = unsafe {
                context
                    .instance
                    .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))?
            };
            let backend =
                RenderBackend::<'static>::new_with_context(surface, Rc::clone(&context), config)?;
            return Ok((backend, context));
        }

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: if config.debug {
                wgpu::InstanceFlags::DEBUG
            } else {
                wgpu::InstanceFlags::default()
            },
            memory_budget_thresholds: Default::default(),
            backend_options: Default::default(),
        });
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))?
        };
        let context = GpuContext::new(instance, &surface, &config).await?;
        let backend =
            RenderBackend::<'static>::new_with_context(surface, Rc::clone(&context), config)?;
        Ok((backend, context))
    }

    pub async fn new(
        surface: wgpu::Surface<'w>,
        instance: wgpu::Instance,
        config: RenderConfig,
    ) -> Result<Self, anyhow::Error> {
        let context = GpuContext::new(instance, &surface, &config).await?;
        Self::new_with_context(surface, context, config)
    }

    pub fn new_with_context(
        surface: wgpu::Surface<'w>,
        context: SharedGpuContext,
        config: RenderConfig,
    ) -> Result<Self, anyhow::Error> {
        let capabilities = surface.get_capabilities(&context.adapter);
        Self::new_for_target(
            RenderTarget::Surface(surface),
            capabilities,
            context,
            config,
        )
    }

    /// Renders into a persistent, single-sample texture for native composition.
    ///
    /// Supports RGBA8/BGRA8 unorm formats with premultiplied alpha. sRGB
    /// attachments are excluded because encoding after blending would not leave
    /// byte-premultiplied output for a direct compositor copy. The host remains
    /// responsible for matching the renderer's color space to its compositor.
    /// After flushing, copy the output on the same queue into a platform-owned
    /// export allocation. No CPU pixel transfer or window surface is required.
    /// Resizing creates a new backing texture; previously cloned handles remain
    /// valid for already queued copies. The host owns export synchronization and
    /// must not hand this mutable rendering target directly to a compositor.
    pub fn to_texture(
        context: SharedGpuContext,
        format: TextureFormat,
        config: RenderConfig,
    ) -> Result<Self, anyhow::Error> {
        if !matches!(
            format,
            TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm
        ) {
            return Err(anyhow!(
                "compositor output requires non-sRGB RGBA8 or BGRA8"
            ));
        }
        let usages = TextureUsages::RENDER_ATTACHMENT
            | TextureUsages::COPY_SRC
            | TextureUsages::TEXTURE_BINDING;
        if !context
            .adapter
            .get_texture_format_features(format)
            .allowed_usages
            .contains(usages)
        {
            return Err(anyhow!(
                "adapter does not support compositor output format {format:?}"
            ));
        }
        Self::new_for_target(
            RenderTarget::Texture(None),
            wgpu::SurfaceCapabilities {
                formats: vec![format],
                present_modes: vec![],
                alpha_modes: vec![CompositeAlphaMode::PreMultiplied],
                usages,
            },
            context,
            config,
        )
    }

    fn new_for_target(
        target: RenderTarget<'w>,
        surface_caps: wgpu::SurfaceCapabilities,
        context: SharedGpuContext,
        config: RenderConfig,
    ) -> Result<Self, anyhow::Error> {
        #[cfg(target_os = "windows")]
        let mut startup_timing = BackendInitTiming::new();
        let adapter = &context.adapter;
        let device = context.device.clone();
        let queue = context.queue.clone();
        let staging_belt =
            OrderedUploads::new(device.clone(), queue.clone(), STAGING_BELT_CHUNK_SIZE);
        let max_surface_dimension = context.max_surface_dimension;
        let surface_format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|format| {
                matches!(
                    format,
                    TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm
                )
            })
            .or_else(|| {
                surface_caps
                    .formats
                    .iter()
                    .copied()
                    .find(|format| format.is_srgb())
            })
            .or_else(|| {
                surface_caps
                    .formats
                    .iter()
                    .copied()
                    .find(|format| *format == TextureFormat::Rgba16Float)
            })
            .or_else(|| surface_caps.formats.first().copied())
            .ok_or_else(|| anyhow!("surface reported no compatible texture formats"))?;
        log::info!(
            "render backend: surface format {:?} (srgb={})",
            surface_format,
            surface_format.is_srgb()
        );
        let alpha_mode =
            if cfg!(target_arch = "wasm32") && config.prefer_browser_premultiplied_alpha {
                CompositeAlphaMode::PreMultiplied
            } else {
                [
                    CompositeAlphaMode::PreMultiplied,
                    CompositeAlphaMode::PostMultiplied,
                    CompositeAlphaMode::Opaque,
                ]
                .into_iter()
                .find(|mode| surface_caps.alpha_modes.contains(mode))
                .or_else(|| surface_caps.alpha_modes.first().copied())
                .ok_or_else(|| anyhow!("surface reported no compatible alpha modes"))?
            };
        #[cfg(target_arch = "wasm32")]
        if alpha_mode == CompositeAlphaMode::Opaque {
            log::debug!("render backend: browser surface only exposes opaque alpha");
        }
        let surface_format_features = adapter.get_texture_format_features(surface_format).flags;
        #[cfg(target_arch = "wasm32")]
        let stencil_format_features = {
            let queried = adapter
                .get_texture_format_features(crate::render_backend::STENCIL_FORMAT)
                .flags;
            if queried.is_empty() {
                surface_format_features
            } else {
                queried
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        let stencil_format_features = adapter
            .get_texture_format_features(crate::render_backend::STENCIL_FORMAT)
            .flags;
        let sample_count = if config.multisampling {
            select_sample_count(surface_format_features, stencil_format_features)
        } else {
            1
        };
        let mut surface_usage = TextureUsages::RENDER_ATTACHMENT;
        if matches!(target, RenderTarget::Texture(_)) {
            surface_usage |= TextureUsages::TEXTURE_BINDING;
        }
        if surface_caps.usages.contains(TextureUsages::COPY_SRC) {
            surface_usage |= TextureUsages::COPY_SRC;
        } else {
            #[cfg(target_arch = "wasm32")]
            log::debug!(
                "render backend: surface does not support COPY_SRC; screenshots will use mirror target"
            );
        }
        let initial_width = config.initial_width.max(1).min(max_surface_dimension);
        let initial_height = config.initial_height.max(1).min(max_surface_dimension);
        if initial_width != config.initial_width || initial_height != config.initial_height {
            log::warn!(
                "render backend: clamped initial surface size from {}x{} to {}x{} (max {})",
                config.initial_width,
                config.initial_height,
                initial_width,
                initial_height,
                max_surface_dimension
            );
        }
        let surface_config = SurfaceConfiguration {
            usage: surface_usage,
            format: surface_format,
            width: initial_width,
            height: initial_height,
            present_mode: PresentMode::Fifo,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2, //TODO 1 for lower latency?
        };
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("configuration");
        }

        fn create_buffer<T: Default + Clone + Pod>(
            device: &Device,
            name: &str,
            size: u64,
            usage_flags: BufferUsages,
        ) -> (Vec<T>, wgpu::Buffer) {
            let data: Vec<T> = vec![T::default(); size as usize];
            let buffer_ref = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(name),
                contents: bytemuck::cast_slice(&data),
                usage: usage_flags,
            });
            (data, buffer_ref)
        }

        let globals = GpuGlobals {
            resolution: [initial_width as f32, initial_height as f32],
            dpr: config.initial_dpr,
            ..Default::default()
        };
        let (_, globals_buffer) = create_buffer::<GpuGlobals>(
            &device,
            "Primitive Buffer",
            1,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );

        let vertex_buffer = create_batch_geometry_buffer::<GpuVertex>(
            &device,
            "Vertex Buffer",
            config.vertex_buffer_size,
            BufferUsages::VERTEX,
        );
        let index_buffer = create_batch_geometry_buffer::<u16>(
            &device,
            "Index Buffer",
            config.index_buffer_size,
            BufferUsages::INDEX,
        );
        let (_, primitive_buffer) = create_buffer::<GpuPrimitive>(
            &device,
            "Primitive Buffer",
            config.primitive_buffer_size,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let (_, transforms_buffer) = create_buffer::<GpuTransform>(
            &device,
            "Transform Buffer",
            config.transforms_buffer_size,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let (_, clip_transforms_buffer) = create_buffer::<GpuTransform>(
            &device,
            "Clip Transform Buffer",
            config.clip_transforms_buffer_size,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let (_, colors_buffer) = create_buffer::<GpuColor>(
            &device,
            "Colors Buffer",
            config.colors_buffer_size,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let (_, gradients_buffer) = create_buffer::<GpuGradient>(
            &device,
            "Gradients Buffer",
            config.gradients_buffer_size,
            BufferUsages::STORAGE | BufferUsages::COPY_DST,
        );
        let (_, materials_buffer) = create_buffer::<GpuMaterial>(
            &device,
            "Materials Buffer",
            config.materials_buffer_size,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let (_, lighting_buffer) = create_buffer::<GpuSceneLighting>(
            &device,
            "Scene Lighting Buffer",
            1,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );

        let batch_transform_bind_group =
            transform_pages::bind_group(&device, &context.transform_layout, &transforms_buffer);
        let scene_transforms = TransformPages::new(context.transform_layout.clone());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &context.primitive_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: primitive_binding(&primitive_buffer, 0),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: primitive_binding(&primitive_buffer, 1),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: colors_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: gradients_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: material_binding(&materials_buffer, 0),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: material_binding(&materials_buffer, 1),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: lighting_buffer.as_entire_binding(),
                },
            ],
            label: Some("bind_group"),
        });

        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("buffers_and_bind_groups");
        }
        let pipeline = context.vector_pipeline(surface_config.format, sample_count);
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("vector_pipeline");
        }

        let texture_renderer = TextureRenderer::with_pipeline_resources(
            &device,
            context.texture_pipeline_resources(surface_config.format, sample_count),
        );
        let attachment_uses = AttachmentUses::default();
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("texture_pipeline");
        }
        let stencil_renderer = StencilRenderer::with_pipeline_resources(
            &device,
            initial_width,
            initial_height,
            sample_count,
            &globals_buffer,
            &clip_transforms_buffer,
            context.stencil_pipeline_resources(surface_config.format, sample_count),
            Some(attachment_uses.clone()),
        );
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("stencil_pipeline");
        }

        let initial_width = initial_width;
        let initial_height = initial_height;
        let initial_dpr = config.initial_dpr;
        let alpha_masks =
            alpha_mask::AlphaMasks::with_resources(Rc::clone(&context.alpha_mask_resources));
        let mesh_rasterizer =
            mesh_paint::MeshRasterizer::with_resources(Rc::clone(&context.mesh_pipeline_resources));
        let empty_mesh_page = Rc::clone(&context.empty_mesh_page);
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("alpha_masks");
        }
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("mesh_pipeline_and_page");
        }
        let mut backend = Self {
            alpha_mesh_pages: HashMap::new(),
            mesh_rasterizer,
            empty_mesh_page,
            alpha_masks,
            context: Rc::clone(&context),
            texture_renderer,
            #[cfg(feature = "3d")]
            solid_renderer: None,
            stencil_renderer,
            source_domain: None,
            #[cfg(test)]
            source_domain_entries: 0,
            target,
            #[cfg(target_arch = "wasm32")]
            browser_canvas: None,
            #[cfg(target_arch = "wasm32")]
            image_trace_pending: false,
            device,
            queue,
            staging_belt,
            config,
            surface_config,
            max_surface_dimension,
            bind_group,
            pipeline,
            compact_color_pipeline: OnceCell::new(),
            full_color_pipeline: OnceCell::new(),
            vertex_buffer,
            index_buffer,
            primitive_buffer,
            transforms_buffer,
            scene_transforms,
            batch_transform_bind_group,
            globals_buffer,
            colors_buffer,
            gradients_buffer,
            materials_buffer,
            lighting_buffer,
            globals,
            index_count: 0,
            multisampled_target: OnceCell::new(),
            share_surface_samples: false,
            shared_samples: None,
            sample_count,
            clear_color: surface_clear_color(alpha_mode),
            active_frame: None,
            output_revision: 0,
            last_output_clear: false,
            capture_target: None,
            #[cfg(feature = "shaders")]
            effects: None,
            retained_surfaces: None,
            pending_clear: false,
            pending_command_buffers: Vec::new(),
            retained_encoder: None,
            attachment_uses,
            staging_belt_pending_recall: false,
            needs_device_poll: false,
            pending_capture_ids: Vec::new(),
            completed_captures: Arc::new(Mutex::new(HashMap::new())),
            memory_diagnostics: MemoryDiagnostics::new(),
        };
        backend.globals.dpr = initial_dpr;
        backend.resize(initial_width, initial_height);
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("backend_and_initial_targets");
        }
        Ok(backend)
    }

    #[cfg(target_arch = "wasm32")]
    fn new_browser_instance(debug: bool) -> wgpu::Instance {
        let descriptor = wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            flags: if debug {
                wgpu::InstanceFlags::DEBUG
            } else {
                wgpu::InstanceFlags::default()
            },
            memory_budget_thresholds: Default::default(),
            backend_options: Default::default(),
        };

        // The detection helper requests and discards an adapter before we can
        // request our own. It is for WebGPU/WebGL selection; this backend is
        // WebGPU-only. Let the real surface/adapter/device attempt report
        // failure to the chassis, which owns Vello CPU fallback selection.
        wgpu::Instance::new(&descriptor)
    }

    fn create_pipeline(
        device: &Device,
        format: TextureFormat,
        sample_count: u32,
        primitive_bind_group_layout: &BindGroupLayout,
        alpha_mask_layout: &BindGroupLayout,
        mesh_paint_layout: &BindGroupLayout,
        transform_layout: &BindGroupLayout,
        capacity: VectorUniformCapacity,
        pass: VectorPass,
    ) -> RenderPipeline {
        let depth = pass == VectorPass::DepthStencil;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Shader"),
            source: wgpu::ShaderSource::Wgsl(
                geometry_shader_source_with_depth(capacity, depth).into(),
            ),
        });
        let render_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Render Pipeline Layout"),
                bind_group_layouts: &[
                    primitive_bind_group_layout,
                    alpha_mask_layout,
                    mesh_paint_layout,
                    transform_layout,
                ],
                immediate_size: 0,
            });

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Render Pipeline"),
            layout: Some(&render_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[GpuVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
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
            depth_stencil: (pass != VectorPass::ColorOnly).then_some(wgpu::DepthStencilState {
                format: crate::render_backend::STENCIL_FORMAT,
                depth_write_enabled: depth,
                depth_compare: if depth {
                    wgpu::CompareFunction::LessEqual
                } else {
                    wgpu::CompareFunction::Always
                },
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
        })
    }

    /// Current stencil clip depth.
    pub fn get_clip_depth(&mut self) -> u32 {
        self.stencil_renderer.clip_depth()
    }

    /// Resize both the physical surface and logical viewport.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.resize_surface(width, height);
        self.set_viewport(width as f32, height as f32, self.globals.dpr);
    }

    pub(crate) fn surface_size(&self) -> (u32, u32) {
        (self.surface_config.width, self.surface_config.height)
    }

    fn surface_color_bytes(&self) -> u64 {
        if let Some(samples) = &self.shared_samples {
            samples.resident_bytes()
        } else if let Some(view) = self.multisampled_target.get() {
            let texture = view.texture();
            texture_storage_bytes(texture.size(), texture.sample_count(), texture.format())
        } else {
            0
        }
    }

    pub(crate) fn surface_scratch_bytes(&self) -> u64 {
        self.surface_color_bytes() + self.stencil_renderer.attachment_bytes()
    }

    pub(crate) fn exclusive_surface_scratch_bytes(&self) -> u64 {
        let color = if self
            .shared_samples
            .as_ref()
            .is_some_and(SurfaceSamples::has_other_owners)
        {
            0
        } else {
            self.surface_color_bytes()
        };
        color + self.stencil_renderer.exclusive_attachment_bytes()
    }

    pub(crate) fn enable_shared_surface_samples(&mut self) {
        // Single-sample surfaces write directly to their own drawable but
        // can still borrow a matching stencil for a complete redraw.
        self.share_surface_samples = true;
    }

    // Only a complete clear can consume samples left by a different surface.
    // Keep concurrent drawables private until ordinary scratch release, avoiding
    // a fresh allocation every frame for repeatedly overlapping submissions.
    fn acquire_surface_samples(&mut self) {
        // A full-size capture can request these before the parent's first
        // write. A single-sample tile can share only its stencil.
        if !self.share_surface_samples
            || self.sample_count <= 1
            || self.multisampled_target.get().is_some()
        {
            return;
        }
        debug_assert!(self.pending_clear && self.source_domain.is_none());
        self.ensure_active_frame();
        let texture = &self.active_frame.as_ref().unwrap().texture;
        let key = (
            texture.width(),
            texture.height(),
            texture.format(),
            self.sample_count,
        );
        self.shared_samples = SurfaceSamples::acquire(
            &self.context.surface_samples,
            key,
            &self.attachment_uses,
            || {
                create_multisampled_framebuffer(
                    &self.device,
                    texture,
                    self.sample_count,
                    &self.attachment_uses,
                )
            },
        )
        .map(|(samples, color)| {
            self.multisampled_target = color.into();
            samples
        });
    }

    // Only a full retained surface redraw can initialize a borrowed stencil.
    // Captures, mirrors and later passes keep their existing clip state.
    fn retained_stencil_load_op(&mut self) -> wgpu::LoadOp<u32> {
        if self.share_surface_samples
            && self.pending_clear
            && self.source_domain.is_none()
            && self
                .retained_surfaces
                .as_ref()
                .is_none_or(|s| s.stack.is_empty())
            && !self.should_render_capture_target()
            && self
                .stencil_renderer
                .borrow_samples(&self.context.surface_samples)
        {
            wgpu::LoadOp::Clear(0)
        } else {
            wgpu::LoadOp::Load
        }
    }

    pub(crate) fn try_release_surface_scratch(&mut self) -> SurfaceScratchRelease {
        if self.active_frame.is_some()
            || self.retained_encoder.is_some()
            || !self.pending_command_buffers.is_empty()
            || self.has_pending_submission_cleanup()
            || !self.pending_capture_ids.is_empty()
            || self.source_domain.is_some()
            || self
                .retained_surfaces
                .as_ref()
                .is_some_and(|s| !s.stack.is_empty())
        {
            return SurfaceScratchRelease::Busy;
        }
        // Only the retained renderer may drop the samples between frames. Its next
        // dirty flush replays all retained nodes from a clear. Low-level partial
        // draws can load previous samples and must keep their attachments.
        let color = self.multisampled_target.take().is_some();
        let shared = self.shared_samples.take().is_some();
        let stencil = self.stencil_renderer.release_attachment();
        if color || shared || stencil {
            SurfaceScratchRelease::Released
        } else {
            SurfaceScratchRelease::AlreadyReleased
        }
    }

    /// Resize the backing surface, clamping to device limits.
    pub fn resize_surface(&mut self, width: u32, height: u32) {
        let max_dim = self.max_surface_dimension.max(1);
        let requested_width = width.max(1);
        let requested_height = height.max(1);
        let width = requested_width.min(max_dim);
        let height = requested_height.min(max_dim);
        if width != requested_width || height != requested_height {
            log::warn!(
                "render backend: clamped surface resize from {}x{} to {}x{} (max {})",
                requested_width,
                requested_height,
                width,
                height,
                max_dim
            );
        }
        self.active_frame = None;
        self.capture_target = None;
        // New backing attachments have undefined contents. Force the next render to clear before
        // translucent retained geometry blends over the target.
        self.pending_clear = true;
        self.pending_command_buffers.clear();
        self.retained_encoder = None;
        self.attachment_uses.discard();
        // Resize abandons encoded uploads. Forget their mask signatures and
        // staging allocations instead of recalling work that was never submitted.
        // Dropped WGPU handles remain alive for any older in-flight commands.
        self.alpha_masks.invalidate();
        self.reset_captures();
        self.staging_belt = OrderedUploads::new(
            self.device.clone(),
            self.queue.clone(),
            STAGING_BELT_CHUNK_SIZE,
        );
        self.staging_belt_pending_recall = false;
        self.needs_device_poll = false;
        self.surface_config.width = width;
        self.surface_config.height = height;
        #[cfg(target_arch = "wasm32")]
        if let Some(canvas) = self.browser_canvas.as_ref() {
            canvas.resize(width, height);
        }
        self.stencil_renderer.resize(&self.device, width, height);
        self.target.configure(&self.device, &self.surface_config);
        self.multisampled_target.take();
        self.shared_samples.take();
    }

    /// Update logical viewport uniforms without reallocating the surface.
    pub fn set_viewport(&mut self, width: f32, height: f32, dpr: [f32; 2]) {
        self.globals.resolution = [width.max(1.0), height.max(1.0)];
        self.globals.dpr = dpr;
        self.queue.write_buffer(
            &self.globals_buffer,
            0,
            bytemuck::cast_slice(&[self.globals]),
        );
    }

    fn finish_retained_encoding(&mut self) {
        if let Some(encoder) = self.retained_encoder.take() {
            // Retained-resource, capture-global, and quad updates share this stream with draws.
            // Seal upload sources only at the encoder boundary, not per node.
            self.staging_belt.finish();
            self.pending_command_buffers.push(encoder.finish());
        }
    }

    fn take_retained_encoder(&mut self) -> wgpu::CommandEncoder {
        // A large mixed scene can alternate thousands of stencil and color passes.
        // One encoder preserves their order without exhausting Metal's finite pool
        // of unsubmitted command buffers while wgpu prepares a queue submission.
        self.retained_encoder.take().unwrap_or_else(|| {
            self.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Retained scene encoder"),
                })
        })
    }

    fn enqueue_command_buffer(&mut self, command_buffer: CommandBuffer) {
        self.finish_retained_encoding();
        self.pending_command_buffers.push(command_buffer);
    }

    fn enqueue_staged_command_buffer(&mut self, encoder: wgpu::CommandEncoder) {
        self.staging_belt.finish();
        self.enqueue_command_buffer(encoder.finish());
        self.staging_belt_pending_recall = true;
        self.needs_device_poll = true;
    }

    pub(crate) fn take_pending_command_buffers(&mut self) -> CommandBatch {
        self.finish_retained_encoding();
        self.attachment_uses
            .take(std::mem::take(&mut self.pending_command_buffers))
    }

    // Only the retained tile loop can promise there is no further partial paint.
    // The ordered batch now owns the writes and resolve. The drawable stays private
    // and unpresented, and the slot stays resident for the next full clear.
    pub(crate) fn release_resolved_surface_samples(&mut self) {
        if self.share_surface_samples
            && !self.pending_clear
            && self.source_domain.is_none()
            && self
                .retained_surfaces
                .as_ref()
                .is_none_or(|s| s.stack.is_empty())
            && self.active_frame.as_ref().is_some_and(|frame| {
                self.multisampled_target.get().is_none() || !frame.color_resolve.needs_resolve()
            })
        {
            self.finish_shared_surface_samples();
        }
    }

    fn finish_shared_surface_samples(&mut self) {
        self.stencil_renderer.finish_shared_samples();
        if self
            .shared_samples
            .as_mut()
            .is_some_and(SurfaceSamples::finish)
        {
            self.multisampled_target.take();
        }
    }

    pub(crate) fn has_pending_submission_cleanup(&self) -> bool {
        self.staging_belt_pending_recall || self.needs_device_poll
    }

    pub(crate) fn complete_submitted_work(&mut self) {
        if self.staging_belt_pending_recall {
            self.staging_belt.after_submit();
            self.staging_belt_pending_recall = false;
        }
        if self.needs_device_poll {
            let _ = self.device.poll(wgpu::PollType::Poll);
            self.needs_device_poll = false;
        }
    }

    pub(crate) fn submit_command_buffers(&self, command_buffers: CommandBatch) {
        self.context.submit_command_buffers(command_buffers);
    }

    pub(crate) fn submit_pending_commands(&mut self) {
        let command_buffers = self.take_pending_command_buffers();
        if !command_buffers.is_empty() {
            self.context.submit_command_buffers(command_buffers);
        }
        self.complete_submitted_work();
    }

    /// Maximum texture dimension supported by the active adapter.
    pub fn max_surface_dimension(&self) -> u32 {
        self.max_surface_dimension
    }

    /// Clones the current offscreen output handle, or returns `None` for a window surface.
    ///
    /// Flush rendering before submitting a copy on this context's queue. The
    /// texture is reused on subsequent frames and replaced on resize; a clone
    /// retains allocation lifetime, not an immutable snapshot of its pixels.
    pub fn output_texture(&self) -> Option<Texture> {
        match &self.target {
            RenderTarget::Texture(texture) => texture.clone(),
            RenderTarget::Surface(_) => None,
        }
    }

    pub fn shared_context_id(&self) -> usize {
        Rc::as_ptr(&self.context) as usize
    }

    pub(crate) fn shared_context(&self) -> SharedGpuContext {
        Rc::clone(&self.context)
    }

    pub(crate) fn needs_screenshot_submission(&self) -> bool {
        !self.pending_capture_ids.is_empty()
    }

    pub(crate) fn request_screenshot_capture(&mut self, request_id: u32) {
        self.pending_capture_ids.push(request_id);
        if !self.surface_supports_copy_src() {
            self.ensure_capture_output();
        }
    }

    pub(crate) fn take_screenshot_capture(&mut self, request_id: u32) -> Option<CapturedFrame> {
        self.completed_captures.lock().ok()?.remove(&request_id)
    }

    pub(crate) fn prepare_mesh_page(
        &mut self,
        page: &mut Option<Rc<mesh_paint::PaintPage>>,
        inputs: &[mesh_paint::MeshInput],
        stats: &mut crate::ResourceChurnStats,
    ) {
        let mut encoder = None;
        let mut mesh_stats = mesh_paint::RasterStats::default();
        if let Err(error) = self.mesh_rasterizer.prepare_page(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.context.mesh_paint_layout,
            page,
            inputs,
            self.globals.dpr,
            &mut mesh_stats,
        ) {
            *page = None;
            // Stable deduplication by failure category, without retaining every animated value.
            thread_local! { static REPORTED: RefCell<HashSet<String>> = RefCell::new(HashSet::new()); }
            REPORTED.with(|reported| {
                if reported.borrow_mut().insert(error.clone()) {
                    log::warn!("{error}; mesh paints no field");
                }
            });
            return;
        }
        stats.mesh_texture_allocations += mesh_stats.texture_allocations;
        stats.mesh_texture_bytes += mesh_stats.texture_bytes;
        stats.mesh_coefficient_upload_bytes += mesh_stats.coefficient_upload_bytes;
        stats.mesh_raster_passes += mesh_stats.raster_passes;
        stats.mesh_cache_hits += mesh_stats.cache_hits;
        stats.mesh_topology_allocations += mesh_stats.topology_allocations;
        if let Some(encoder) = encoder {
            self.enqueue_command_buffer(encoder.finish());
        }
    }

    fn create_retained_bind_group(
        &self,
        primitive_buffer: &wgpu::Buffer,
        colors_buffer: &wgpu::Buffer,
        gradients_buffer: &wgpu::Buffer,
        materials_buffer: &wgpu::Buffer,
        capacity: VectorUniformCapacity,
    ) -> BindGroup {
        self.create_retained_bind_group_with_depth(
            primitive_buffer,
            colors_buffer,
            gradients_buffer,
            materials_buffer,
            capacity,
            None,
        )
    }

    fn create_retained_bind_group_with_depth(
        &self,
        primitive_buffer: &wgpu::Buffer,
        colors_buffer: &wgpu::Buffer,
        gradients_buffer: &wgpu::Buffer,
        materials_buffer: &wgpu::Buffer,
        capacity: VectorUniformCapacity,
        depth: Option<&wgpu::Buffer>,
    ) -> BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: self.globals_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: primitive_binding_for(primitive_buffer, 0, capacity),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: primitive_binding_for(primitive_buffer, 1, capacity),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: colors_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: gradients_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: material_binding_for(materials_buffer, 0, capacity),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: material_binding_for(materials_buffer, 1, capacity),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: self.lighting_buffer.as_entire_binding(),
            },
        ];
        if let Some(buffer) = depth {
            entries.push(wgpu::BindGroupEntry {
                binding: 8,
                resource: buffer.as_entire_binding(),
            });
        }
        #[cfg(feature = "3d")]
        let sample_locations = depth.map(|_| self.context.opaque_sample_locations(self.sample_count));
        #[cfg(feature = "3d")]
        if let Some(buffer) = &sample_locations {
            entries.push(wgpu::BindGroupEntry {
                binding: 9,
                resource: buffer.as_entire_binding(),
            });
        }
        let layout = &self.context.primitive_bind_group_layout;
        #[cfg(feature = "3d")]
        let layout = if depth.is_some() {
            &self.context.opaque_primitive_layout
        } else {
            layout
        };
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout,
            entries: &entries,
            label: Some("retained_bind_group"),
        })
    }

    // Surface format and sample count stay fixed across resizes. Cache one
    // handle per tier here to avoid a context lookup for each vector draw.
    fn color_vector_pipeline(&self, capacity: VectorUniformCapacity) -> &RenderPipeline {
        let slot = match capacity {
            VectorUniformCapacity::Compact => &self.compact_color_pipeline,
            VectorUniformCapacity::Full => &self.full_color_pipeline,
        };
        slot.get_or_init(|| {
            self.context.vector_pipeline_for_pass(
                self.surface_config.format,
                self.sample_count,
                capacity,
                VectorPass::ColorOnly,
            )
        })
    }

    pub(crate) fn create_vector_resource_from_shared(
        &self,
        shared: Rc<SharedRetainedVectorResource>,
    ) -> RetainedVectorResource {
        RetainedVectorResource {
            pipeline: self.context.vector_pipeline_for(
                self.surface_config.format,
                self.sample_count,
                shared.uniform_capacity,
            ),
            mesh_bind_group: None,
            bind_group: self.create_retained_bind_group(
                &shared._primitive_buffer,
                &shared._colors_buffer,
                &shared._gradients_buffer,
                &shared._materials_buffer,
                shared.uniform_capacity,
            ),
            shared,
        }
    }

    pub(crate) fn create_shared_vector_resource(
        &self,
        buffers: &mut CpuBuffers,
        retained_primitives: &[GpuPrimitive],
    ) -> (Rc<SharedRetainedVectorResource>, u64) {
        let (vertices, indices, _, _, mut colors, gradients, mut materials) =
            aligned_cpu_buffers(buffers);
        let vertex_capacity = vertices.len();
        let index_capacity = indices.len();
        let primitive_capacity = retained_primitives.len();
        let color_capacity = colors.len();
        let gradient_capacity = gradients.len();
        let material_capacity = materials.len();
        let uniform_capacity = VectorUniformCapacity::for_counts(
            primitive_capacity,
            color_capacity,
            material_capacity,
        );
        #[cfg(test)]
        let uniform_capacity = if self.config.force_full_vector_uniforms {
            VectorUniformCapacity::Full
        } else {
            uniform_capacity
        };
        let mut primitives = retained_primitives.to_vec();
        primitives.resize(uniform_capacity.entries(), GpuPrimitive::default());
        colors.resize(uniform_capacity.entries(), GpuColor::default());
        materials.resize(uniform_capacity.entries(), GpuMaterial::default());
        let upload_bytes = (std::mem::size_of_val(vertices.as_slice())
            + std::mem::size_of_val(indices.as_slice())
            + std::mem::size_of_val(primitives.as_slice())
            + std::mem::size_of_val(colors.as_slice())
            + std::mem::size_of_val(gradients.as_slice())
            + std::mem::size_of_val(materials.as_slice())) as u64;
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Retained Vertex Buffer"),
                contents: bytemuck::cast_slice(&vertices),
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            });
        let index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Retained Index Buffer"),
                contents: bytemuck::cast_slice(&indices),
                usage: BufferUsages::INDEX | BufferUsages::COPY_DST,
            });
        let primitive_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Retained Primitive Buffer"),
                contents: bytemuck::cast_slice(&primitives),
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            });
        let colors_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Retained Color Buffer"),
                contents: bytemuck::cast_slice(&colors),
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            });
        let gradients_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Retained Gradient Buffer"),
                contents: bytemuck::cast_slice(&gradients),
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            });
        let materials_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Retained Material Buffer"),
                contents: bytemuck::cast_slice(&materials),
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            });
        let cache_budget_bytes = buffer_accounting::retained_buffer_cache_bytes(
            self.context.backend,
            upload_bytes,
            [
                &vertex_buffer,
                &index_buffer,
                &primitive_buffer,
                &colors_buffer,
                &gradients_buffer,
                &materials_buffer,
            ]
            .into_iter()
            .map(|buffer| (buffer.size(), buffer.usage())),
        );
        (
            Rc::new(SharedRetainedVectorResource {
                uniform_capacity,
                cache_budget_bytes,
                vertex_buffer,
                index_buffer,
                index_count: buffers.geometry.indices.len() as u32,
                transform_runs: transform_runs(&buffers.geometry, retained_primitives),
                vertex_capacity,
                index_capacity,
                primitive_capacity,
                color_capacity,
                gradient_capacity,
                material_capacity,
                _primitive_buffer: primitive_buffer,
                _colors_buffer: colors_buffer,
                _gradients_buffer: gradients_buffer,
                _materials_buffer: materials_buffer,
            }),
            upload_bytes,
        )
    }

    pub(crate) fn update_vector_resource(
        &mut self,
        resource: &mut RetainedVectorResource,
        buffers: &mut CpuBuffers,
        retained_primitives: &[GpuPrimitive],
        dirty: VectorResourceDirty,
    ) -> Option<u64> {
        let shared = Rc::get_mut(&mut resource.shared)?;
        let mut geometry = None;
        if dirty.geometry {
            let aligned = aligned_geometry_buffers(buffers);
            if aligned.0.len() > shared.vertex_capacity || aligned.1.len() > shared.index_capacity {
                return None;
            }
            geometry = Some(aligned);
        }

        if dirty.primitives && retained_primitives.len() > shared.primitive_capacity {
            return None;
        }

        let mut fill = None;
        if dirty.fill {
            let colors = aligned_pod_slice(&buffers.colors);
            let gradients = aligned_pod_slice(&buffers.gradients);
            let materials = aligned_pod_slice(&buffers.materials);
            if colors.len() > shared.color_capacity
                || gradients.len() > shared.gradient_capacity
                || materials.len() > shared.material_capacity
            {
                return None;
            }
            fill = Some((colors, gradients, materials));
        }

        // Queue writes to the destination would also change earlier, still
        // unsubmitted draws. Ordered copies preserve each encoded version.
        let mut encoder = self.take_retained_encoder();
        let mut upload_bytes = 0;
        if dirty.geometry {
            let (vertices, indices) =
                geometry.expect("aligned geometry should be available for dirty geometry");
            upload_bytes += std::mem::size_of_val(vertices.as_slice()) as u64;
            upload_bytes += std::mem::size_of_val(indices.as_slice()) as u64;
            self.staging_belt.write(
                &mut encoder,
                &shared.vertex_buffer,
                bytemuck::cast_slice(&vertices),
            );
            self.staging_belt.write(
                &mut encoder,
                &shared.index_buffer,
                bytemuck::cast_slice(&indices),
            );
        }
        if dirty.primitives {
            upload_bytes += std::mem::size_of_val(retained_primitives) as u64;
            self.staging_belt.write(
                &mut encoder,
                &shared._primitive_buffer,
                bytemuck::cast_slice(retained_primitives),
            );
        }
        if dirty.fill {
            let (colors, gradients, materials) =
                fill.expect("aligned fill should be available for dirty fill");
            upload_bytes += std::mem::size_of_val(colors.as_slice()) as u64;
            upload_bytes += std::mem::size_of_val(gradients.as_slice()) as u64;
            upload_bytes += std::mem::size_of_val(materials.as_slice()) as u64;
            self.staging_belt.write(
                &mut encoder,
                &shared._colors_buffer,
                bytemuck::cast_slice(&colors),
            );
            self.staging_belt.write(
                &mut encoder,
                &shared._gradients_buffer,
                bytemuck::cast_slice(&gradients),
            );
            self.staging_belt.write(
                &mut encoder,
                &shared._materials_buffer,
                bytemuck::cast_slice(&materials),
            );
        }
        self.retained_encoder = Some(encoder);
        self.staging_belt_pending_recall = true;
        self.needs_device_poll = true;
        if dirty.geometry || dirty.primitives {
            shared.transform_runs = transform_runs(&buffers.geometry, retained_primitives);
        }
        shared.index_count = buffers.geometry.indices.len() as u32;
        Some(upload_bytes)
    }

    pub(crate) fn update_scene_transforms(&mut self, transforms: &[GpuTransform]) {
        self.scene_transforms
            .update(&self.device, &self.queue, transforms);
    }

    pub(crate) fn update_scene_clip_transforms(&mut self, transforms: &[GpuTransform]) {
        self.stencil_renderer
            .update_transforms(&self.device, &self.queue, transforms);
    }

    fn draw_transform_runs<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        resource: &'a RetainedVectorResource,
    ) {
        for run in &resource.shared.transform_runs {
            pass.set_bind_group(3, self.scene_transforms.bind_group(run.page), &[]);
            pass.draw_indexed(run.indices.clone(), 0, 0..1);
        }
    }

    #[allow(dead_code)]
    pub(crate) fn draw_vector_resource(&mut self, resource: &RetainedVectorResource) {
        if !resource.is_drawable() {
            return;
        }

        let load_op = self.take_color_load_op();
        self.ensure_active_frame();
        let screen_texture = self.surface_color_write_view();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Retained Render Encoder"),
            });

        {
            let (stencil_texture, stencil_index) = self.stencil_renderer.get_stencil();
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Retained Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: screen_texture,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load_op,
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
            render_pass.set_pipeline(resource.pipeline.as_ref());
            render_pass.set_bind_group(0, &resource.bind_group, &[]);
            render_pass.set_bind_group(
                2,
                resource
                    .mesh_bind_group
                    .as_ref()
                    .unwrap_or(&self.empty_mesh_page.bind_group),
                &[],
            );
            render_pass.set_bind_group(1, self.alpha_masks.bind_group(None), &[]);
            render_pass.set_vertex_buffer(0, resource.shared.vertex_buffer.slice(..));
            render_pass.set_stencil_reference(stencil_index);
            render_pass
                .set_index_buffer(resource.shared.index_buffer.slice(..), IndexFormat::Uint16);
            self.draw_transform_runs(&mut render_pass, resource);
        }

        if self.should_render_capture_target() {
            self.ensure_capture_target();
            let capture_load_op = self.take_capture_color_load_op(load_op);
            let capture_target = self.capture_target.as_ref().unwrap();
            let capture_texture = capture_target.color_write_view();
            let (stencil_texture, stencil_index) = self.stencil_renderer.get_stencil();
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Retained Screenshot Mirror Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: capture_texture,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: capture_load_op,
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
            render_pass.set_pipeline(resource.pipeline.as_ref());
            render_pass.set_bind_group(0, &resource.bind_group, &[]);
            render_pass.set_bind_group(
                2,
                resource
                    .mesh_bind_group
                    .as_ref()
                    .unwrap_or(&self.empty_mesh_page.bind_group),
                &[],
            );
            render_pass.set_bind_group(1, self.alpha_masks.bind_group(None), &[]);
            render_pass.set_vertex_buffer(0, resource.shared.vertex_buffer.slice(..));
            render_pass.set_stencil_reference(stencil_index);
            render_pass
                .set_index_buffer(resource.shared.index_buffer.slice(..), IndexFormat::Uint16);
            self.draw_transform_runs(&mut render_pass, resource);
        }

        self.enqueue_command_buffer(encoder.finish());
    }

    pub(crate) fn source_domain_geometry(
        &self,
        margin: f32,
    ) -> Option<(data::GpuGlobals, [u32; 2])> {
        let dpr = self.globals.dpr;
        let gutter = [
            (margin * dpr[0]).ceil() + 1.0,
            (margin * dpr[1]).ceil() + 1.0,
        ];
        let extent = [
            self.surface_config.width as f64 + 2.0 * gutter[0] as f64,
            self.surface_config.height as f64 + 2.0 * gutter[1] as f64,
        ];
        if dpr.iter().any(|v| !v.is_finite() || *v <= 0.0)
            || extent
                .iter()
                .any(|v| !v.is_finite() || *v < 1.0 || *v > self.max_surface_dimension as f64)
        {
            return None;
        }
        let width = extent[0] as u32;
        let height = extent[1] as u32;
        let mut globals = self.globals;
        globals.origin = [-gutter[0] / dpr[0], -gutter[1] / dpr[1]];
        globals.resolution = [width as f32 / dpr[0], height as f32 / dpr[1]];
        Some((globals, [width, height]))
    }

    pub(crate) fn begin_source_domain(&mut self, margin: f32) -> bool {
        assert!(self.source_domain.is_none());
        let Some((globals, [width, height])) = self.source_domain_geometry(margin) else {
            log::error!("alpha-source feather domain exceeds GPU texture limits");
            return false;
        };
        #[cfg(test)]
        {
            self.source_domain_entries += 1;
        }
        // The padded domain is a coordinate system, not a render target. Source
        // geometry draws only inside begin_bounded_capture, with its own stencil;
        // filtering a cached alpha source likewise uses its own cropped targets.
        self.source_domain = Some((
            self.globals,
            self.surface_config.width,
            self.surface_config.height,
        ));
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.globals = globals;
        true
    }

    pub(crate) fn end_source_domain(&mut self) {
        let (globals, width, height) = self.source_domain.take().expect("source domain is active");
        self.globals = globals;
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.stage_bounded_capture_globals();
    }

    pub(crate) fn render_captured_alpha(
        &mut self,
        id: u32,
        signature: u64,
        key: capture::CaptureKey,
        feather: f32,
        parent: Option<u32>,
    ) {
        let (view, source) = self
            .retained_surfaces
            .as_ref()
            .unwrap()
            .texture_view(key, self.globals);
        // Keep the source's pixel grid, but process only its coverage and Gaussian
        // support. The parent mask has its own domain; sampling maps between them.
        let halo = self
            .globals
            .dpr
            .map(|dpr| ((3.0 * feather.max(0.0) * dpr).ceil() as u32).saturating_add(1));
        let left = source.0.saturating_sub(halo[0]);
        let top = source.1.saturating_sub(halo[1]);
        let right = source
            .0
            .saturating_add(source.2)
            .saturating_add(halo[0])
            .min(self.surface_config.width);
        let bottom = source
            .1
            .saturating_add(source.3)
            .saturating_add(halo[1])
            .min(self.surface_config.height);
        let size = [right - left, bottom - top];
        let mut globals = self.globals;
        globals.origin[0] += left as f32 / globals.dpr[0];
        globals.origin[1] += top as f32 / globals.dpr[1];
        globals.resolution = [
            size[0] as f32 / globals.dpr[0],
            size[1] as f32 / globals.dpr[1],
        ];
        let crop = [
            (source.0 - left) as f32 / size[0] as f32,
            (source.1 - top) as f32 / size[1] as f32,
            source.2 as f32 / size[0] as f32,
            source.3 as f32 / size[1] as f32,
        ];
        let mut encoder = None;
        self.alpha_masks.render(
            &self.device,
            &mut encoder,
            &mut self.staging_belt,
            id,
            signature,
            &[],
            size,
            globals,
            feather,
            parent,
            Some((&view, crop)),
            &self.empty_mesh_page.bind_group,
        );
        if let Some(encoder) = encoder {
            self.enqueue_staged_command_buffer(encoder);
        }
    }

    pub(crate) fn render_alpha_mask(
        &mut self,
        id: u32,
        signature: u64,
        draws: &[alpha_mask::Draw],
        feather: f32,
        parent: Option<u32>,
        meshes: &[mesh_paint::MeshInput],
        stats: &mut crate::ResourceChurnStats,
    ) {
        let mut page = self.alpha_mesh_pages.remove(&id);
        self.prepare_mesh_page(&mut page, meshes, stats);
        if let Some(page) = page {
            self.alpha_mesh_pages.insert(id, page);
        }
        let mut encoder = None;
        self.alpha_masks.render(
            &self.device,
            &mut encoder,
            &mut self.staging_belt,
            id,
            signature,
            draws,
            [
                self.surface_config.width.max(1),
                self.surface_config.height.max(1),
            ],
            self.globals,
            feather,
            parent,
            None,
            self.alpha_mesh_pages
                .get(&id)
                .map_or(&self.empty_mesh_page.bind_group, |page| &page.bind_group),
        );
        if let Some(encoder) = encoder {
            self.enqueue_staged_command_buffer(encoder);
        }
    }

    pub(crate) fn draw_retained_segments(
        &mut self,
        segments: Vec<RetainedBatchSegment<'_>>,
        finish_surface: bool,
    ) -> u64 {
        if segments.is_empty() {
            return 0;
        }
        // Screenshot mirrors share the stencil texture with the presentation target.
        // Draw each segment to both targets before advancing that shared stack.
        if self.should_render_capture_target() {
            let mut passes = 0;
            for segment in segments {
                self.sync_stencil_stack(segment.stencil_depth, &segment.clips);
                if physical_scissor_rect(
                    segment.run.scissor,
                    self.globals.dpr,
                    self.globals.origin,
                    self.surface_config.width,
                    self.surface_config.height,
                )
                .is_some()
                {
                    passes += 2;
                }
                self.draw_retained_batch_runs(&[segment.run]);
            }
            return passes;
        }
        let mut runs = Vec::with_capacity(segments.len());
        let mut syncs = Vec::with_capacity(segments.len());
        for segment in segments {
            syncs.push(self.stencil_renderer.prepare_stencil_stack_sync(
                &self.device,
                segment.stencil_depth,
                &segment.clips,
                self.globals,
            ));
            runs.push(segment.run);
        }
        self.draw_retained_batch_runs_with_sync(&runs, &syncs, finish_surface);
        1
    }

    pub(crate) fn draw_retained_batch_runs(&mut self, runs: &[RetainedBatchRun<'_>]) {
        self.draw_retained_batch_runs_with_sync(runs, &[], false);
    }

    fn draw_retained_batch_runs_with_sync(
        &mut self,
        runs: &[RetainedBatchRun<'_>],
        syncs: &[stencil::PreparedStencilSync],
        finish_surface: bool,
    ) {
        if runs.iter().all(|run| run.draws.is_empty()) {
            return;
        }

        let physical_scissors: Vec<_> = runs
            .iter()
            .map(|run| {
                physical_scissor_rect(
                    run.scissor,
                    self.globals.dpr,
                    self.globals.origin,
                    self.surface_config.width,
                    self.surface_config.height,
                )
            })
            .collect();
        if syncs.is_empty()
            && runs
                .iter()
                .zip(physical_scissors.iter())
                .all(|(run, scissor)| run.draws.is_empty() || scissor.is_none())
        {
            return;
        }

        #[cfg(feature = "3d")]
        let solid_depth = runs.iter().any(|run| {
            run.draws
                .iter()
                .any(|d| matches!(d, RetainedDraw::Solid(..) | RetainedDraw::OpaqueVector(..)))
        });
        #[cfg(not(feature = "3d"))]
        let solid_depth = false;
        let mirrored = self.should_render_capture_target();
        // A fresh stencil contains zero everywhere. Defer its allocation until a
        // clip or another pipeline needs it, including inside bounded captures.
        let color_only = self.config.reduce_attachment_memory
            && !self.stencil_renderer.has_attachment()
            && self.stencil_renderer.clip_depth() == 0
            && !mirrored
            && syncs.iter().all(stencil::PreparedStencilSync::is_empty)
            && runs.iter().all(|run| {
                run.stencil_index == 0
                    && run
                        .draws
                        .iter()
                        .all(|d| matches!(d, RetainedDraw::Vector(_)))
            });
        // Acquire shared stencil before consuming the tile's pending color clear.
        let stencil_load = if color_only {
            wgpu::LoadOp::Load
        } else {
            self.retained_stencil_load_op()
        };
        let load_op = self.take_color_load_op();
        self.ensure_active_frame();
        let mut encoder = self.take_retained_encoder();

        {
            let screen_texture = self.current_color_write_view();
            // A final retained draw can resolve its own target. Store the samples
            // as well: a later write dirties this pair again, and an empty or
            // composite-only tail still resolves at its consumer boundary.
            let resolve_target = (finish_surface && self.sample_count > 1).then(|| {
                if let Some(target) = self.retained_surfaces.as_ref().and_then(|s| s.stack.last()) {
                    target.color_resolve.mark_resolved();
                    target.color.view()
                } else {
                    let frame = self.active_frame.as_ref().unwrap();
                    frame.color_resolve.mark_resolved();
                    &frame.view
                }
            });
            let stencil = (!color_only).then(|| self.stencil_renderer.get_stencil().0);
            let depth_stencil_attachment =
                stencil.map(|view| wgpu::RenderPassDepthStencilAttachment {
                    view,
                    // One non-mirrored batch contains the whole depth scene, across
                    // all clip changes. Mirrors load the depth shared by their segments.
                    depth_ops: solid_depth.then_some(wgpu::Operations {
                        load: if mirrored {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(1.)
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: stencil_load,
                        store: wgpu::StoreOp::Store,
                    }),
                });
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Retained Batch Runs Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &screen_texture,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: load_op,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            for (index, (run, scissor)) in runs.iter().zip(physical_scissors.iter()).enumerate() {
                if let Some(sync) = syncs.get(index).filter(|sync| !sync.is_empty()) {
                    self.stencil_renderer.encode_prepared_stencil_sync(
                        &mut render_pass,
                        sync,
                        true,
                    );
                }
                let Some(scissor) = scissor else {
                    continue;
                };
                if run.draws.is_empty() {
                    continue;
                }
                if !color_only {
                    render_pass.set_stencil_reference(run.stencil_index);
                }
                render_pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                render_pass.set_bind_group(1, self.alpha_masks.bind_group(run.alpha_mask), &[]);
                for draw in &run.draws {
                    match draw {
                        #[cfg(feature = "3d")]
                        RetainedDraw::Solid(resource, count) => self.solid_renderer.as_ref().unwrap().draw(
                            resource,
                            *count,
                            self.alpha_masks.bind_group(run.alpha_mask),
                            &mut render_pass,
                        ),
                        #[cfg(feature = "shaders")]
                        RetainedDraw::Effect(id) => {
                            if let Some(effects) = &self.effects {
                                effects.draw(*id, &mut render_pass);
                            }
                        }
                        RetainedDraw::Vector(resource) => {
                            if !resource.is_drawable() {
                                continue;
                            }
                            render_pass.set_pipeline(if color_only {
                                self.color_vector_pipeline(resource.shared.uniform_capacity)
                            } else {
                                resource.pipeline.as_ref()
                            });
                            render_pass.set_bind_group(0, &resource.bind_group, &[]);
                            render_pass.set_bind_group(
                                2,
                                resource
                                    .mesh_bind_group
                                    .as_ref()
                                    .unwrap_or(&self.empty_mesh_page.bind_group),
                                &[],
                            );
                            render_pass
                                .set_vertex_buffer(0, resource.shared.vertex_buffer.slice(..));
                            render_pass.set_index_buffer(
                                resource.shared.index_buffer.slice(..),
                                IndexFormat::Uint16,
                            );
                            self.draw_transform_runs(&mut render_pass, resource);
                        }
                        #[cfg(feature = "3d")]
                        RetainedDraw::OpaqueVector(resource, depth) => {
                            if !resource.is_drawable() {
                                continue;
                            }
                            render_pass.set_pipeline(depth.pipeline.as_ref());
                            render_pass.set_bind_group(0, &depth.bind_group, &[]);
                            render_pass.set_bind_group(
                                2,
                                resource
                                    .mesh_bind_group
                                    .as_ref()
                                    .unwrap_or(&self.empty_mesh_page.bind_group),
                                &[],
                            );
                            render_pass
                                .set_vertex_buffer(0, resource.shared.vertex_buffer.slice(..));
                            render_pass.set_index_buffer(
                                resource.shared.index_buffer.slice(..),
                                IndexFormat::Uint16,
                            );
                            self.draw_transform_runs(&mut render_pass, resource);
                        }
                        RetainedDraw::Image { texture, draw } => {
                            self.texture_renderer.draw_retained_image_in_pass(
                                &mut render_pass,
                                texture,
                                &draw.resource,
                            );
                        }
                    }
                }
            }
        }

        if mirrored {
            self.ensure_capture_target();
            let capture_load_op = self.take_capture_color_load_op(load_op);
            let capture_target = self.capture_target.as_ref().unwrap();
            let capture_texture = capture_target.color_write_view();
            let stencil_texture = self.stencil_renderer.stencil_view_clone();
            let depth_stencil_attachment = Some(wgpu::RenderPassDepthStencilAttachment {
                view: &stencil_texture,
                depth_ops: solid_depth.then_some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            });
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Retained Batch Runs Screenshot Mirror Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: capture_texture,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: capture_load_op,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for (run, scissor) in runs.iter().zip(physical_scissors.iter()) {
                let Some(scissor) = scissor else {
                    continue;
                };
                if run.draws.is_empty() {
                    continue;
                }
                render_pass.set_stencil_reference(run.stencil_index);
                render_pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                render_pass.set_bind_group(1, self.alpha_masks.bind_group(run.alpha_mask), &[]);
                for draw in &run.draws {
                    match draw {
                        #[cfg(feature = "3d")]
                        RetainedDraw::Solid(resource, count) => self.solid_renderer.as_ref().unwrap().draw(
                            resource,
                            *count,
                            self.alpha_masks.bind_group(run.alpha_mask),
                            &mut render_pass,
                        ),
                        #[cfg(feature = "shaders")]
                        RetainedDraw::Effect(id) => {
                            if let Some(effects) = &self.effects {
                                effects.draw(*id, &mut render_pass);
                            }
                        }
                        RetainedDraw::Vector(resource) => {
                            if !resource.is_drawable() {
                                continue;
                            }
                            render_pass.set_pipeline(resource.pipeline.as_ref());
                            render_pass.set_bind_group(0, &resource.bind_group, &[]);
                            render_pass.set_bind_group(
                                2,
                                resource
                                    .mesh_bind_group
                                    .as_ref()
                                    .unwrap_or(&self.empty_mesh_page.bind_group),
                                &[],
                            );
                            render_pass
                                .set_vertex_buffer(0, resource.shared.vertex_buffer.slice(..));
                            render_pass.set_index_buffer(
                                resource.shared.index_buffer.slice(..),
                                IndexFormat::Uint16,
                            );
                            self.draw_transform_runs(&mut render_pass, resource);
                        }
                        #[cfg(feature = "3d")]
                        RetainedDraw::OpaqueVector(resource, depth) => {
                            if !resource.is_drawable() {
                                continue;
                            }
                            render_pass.set_pipeline(depth.pipeline.as_ref());
                            render_pass.set_bind_group(0, &depth.bind_group, &[]);
                            render_pass.set_bind_group(
                                2,
                                resource
                                    .mesh_bind_group
                                    .as_ref()
                                    .unwrap_or(&self.empty_mesh_page.bind_group),
                                &[],
                            );
                            render_pass
                                .set_vertex_buffer(0, resource.shared.vertex_buffer.slice(..));
                            render_pass.set_index_buffer(
                                resource.shared.index_buffer.slice(..),
                                IndexFormat::Uint16,
                            );
                            self.draw_transform_runs(&mut render_pass, resource);
                        }
                        RetainedDraw::Image { texture, draw } => {
                            self.texture_renderer.draw_retained_image_in_pass(
                                &mut render_pass,
                                texture,
                                &draw.resource,
                            );
                        }
                    }
                }
            }
        }

        self.retained_encoder = Some(encoder);
    }

    pub(crate) fn sync_stencil_stack(&mut self, depth: u32, clips: &[stencil::SceneClipDraw<'_>]) {
        if !self.stencil_renderer.has_stack_change(depth, clips.len()) {
            return;
        }
        let mut encoder = self.take_retained_encoder();
        let prepared = self.stencil_renderer.prepare_stencil_stack_sync(
            &self.device,
            depth,
            clips,
            self.globals,
        );
        self.stencil_renderer
            .encode_stencil_pass(&mut encoder, &prepared);
        self.retained_encoder = Some(encoder);
    }

    pub(crate) fn retain_stencil_resources(&mut self, active_signatures: &HashSet<u64>) {
        self.stencil_renderer.retain_geometry(active_signatures);
        if let Some(surfaces) = &mut self.retained_surfaces {
            surfaces.retain_stencil_resources(active_signatures);
        }
    }

    pub(crate) fn create_cached_texture(
        &self,
        identity: &str,
        version: u64,
        rgba: &[u8],
        rgba_width: u32,
        rgba_height: u32,
    ) -> (CachedTextureResource, bool) {
        self.texture_renderer.create_cached_texture(
            &self.device,
            &self.queue,
            &self.globals_buffer,
            &mut self.context.image_textures.borrow_mut(),
            identity,
            version,
            rgba,
            rgba_width,
            rgba_height,
        )
    }

    pub(crate) fn create_image_draw(
        &self,
        image_key: String,
        transform: Transform2D,
        rect: Box2D,
        opacity: f32,
    ) -> RetainedImageDraw {
        let corners = transformed_corners(&rect, &transform);
        let verts = corners_to_texture_vertices(corners, opacity);
        let resource =
            self.texture_renderer
                .create_retained_image_resource(&self.device, image_key, verts);
        RetainedImageDraw { resource }
    }

    pub(crate) fn create_projected_image_draw(
        &self,
        image_key: String,
        plane: pax_runtime_api::math::ProjectedPlane,
        rect: Box2D,
        opacity: f32,
    ) -> RetainedImageDraw {
        let corners = [
            rect.min,
            crate::point(rect.max.x, rect.min.y),
            crate::point(rect.min.x, rect.max.y),
            rect.max,
        ];
        let mut verts = corners_to_texture_vertices(corners.map(|p| p.to_array()), opacity);
        for (vertex, point) in verts.iter_mut().zip(corners) {
            let h = plane
                .matrix()
                .transform_homogeneous([point.x as f64, point.y as f64, 0., 1.]);
            vertex.position = [h[0], h[1], 0., h[3]].map(|v| v as f32);
            if plane.clips_depth() {
                vertex.camera_clip = plane
                    .camera_clip_rows()
                    .map(|r| (r[0] * point.x as f64 + r[1] * point.y as f64 + r[2]) as f32);
            }
        }
        let resource =
            self.texture_renderer
                .create_retained_image_resource(&self.device, image_key, verts);
        RetainedImageDraw { resource }
    }

    #[allow(dead_code)]
    pub(crate) fn update_image_draw(
        &self,
        draw: &RetainedImageDraw,
        transform: Transform2D,
        rect: Box2D,
        opacity: f32,
    ) {
        let corners = transformed_corners(&rect, &transform);
        let verts = corners_to_texture_vertices(corners, opacity);
        self.texture_renderer
            .update_retained_image_resource(&self.queue, &draw.resource, verts);
    }

    #[allow(dead_code)]
    pub(crate) fn draw_image_resource(
        &mut self,
        texture: &CachedTextureResource,
        draw: &RetainedImageDraw,
    ) {
        let clear_target = std::mem::take(&mut self.pending_clear);
        self.ensure_active_frame();
        let screen_texture = self.surface_color_write_view();
        self.texture_renderer.draw_retained_image(
            &self.device,
            &self.queue,
            screen_texture,
            None,
            &self.stencil_renderer,
            clear_target,
            self.clear_color,
            texture,
            &draw.resource,
        );
        if self.should_render_capture_target() {
            self.ensure_capture_target();
            let capture_clear_target = self.take_capture_clear_target(clear_target);
            let capture_target = self.capture_target.as_ref().unwrap();
            let capture_texture = capture_target.color_write_view();
            self.texture_renderer.draw_retained_image(
                &self.device,
                &self.queue,
                capture_texture,
                None,
                &self.stencil_renderer,
                capture_clear_target,
                self.clear_color,
                texture,
                &draw.resource,
            );
        }
    }

    fn write_buffers(&mut self, buffers: &mut CpuBuffers, encoder: &mut wgpu::CommandEncoder) {
        let CpuBuffers {
            geometry: ref mut geom,
            ref mut primitives,
            ref mut colors,
            ref mut gradients,
            ref mut materials,
            ref mut transforms,
            mesh_paints: _,
        } = buffers;
        //Add ghost triangles to follow COPY_BUFFER_ALIGNMENT requirement
        const ALIGNMENT: usize = 16;
        while geom.indices.len() * std::mem::size_of::<u16>() % ALIGNMENT != 0 {
            geom.indices.push(0);
            geom.indices.push(0);
            geom.indices.push(0);
        }
        while geom.vertices.len() * std::mem::size_of::<GpuVertex>() % ALIGNMENT != 0 {
            geom.vertices.push(GpuVertex::default());
        }
        while primitives.len() * std::mem::size_of::<GpuPrimitive>() % ALIGNMENT != 0 {
            primitives.push(GpuPrimitive::default());
        }
        while transforms.len() * std::mem::size_of::<GpuTransform>() % ALIGNMENT != 0 {
            transforms.push(GpuTransform::default());
        }
        while colors.len() * std::mem::size_of::<GpuColor>() % ALIGNMENT != 0 {
            colors.push(GpuColor::default());
        }
        while gradients.len() * std::mem::size_of::<GpuGradient>() % ALIGNMENT != 0 {
            gradients.push(GpuGradient::default());
        }
        while materials.len() * std::mem::size_of::<GpuMaterial>() % ALIGNMENT != 0 {
            materials.push(GpuMaterial::default());
        }

        self.resize_shared_buffers_if_needed(
            geom.indices.len(),
            geom.vertices.len(),
            primitives.len(),
            transforms.len(),
            colors.len(),
            gradients.len(),
            materials.len(),
        );

        write_staged_buffer(
            &mut self.staging_belt,
            encoder,
            &self.index_buffer,
            bytemuck::cast_slice(&geom.indices),
        );
        write_staged_buffer(
            &mut self.staging_belt,
            encoder,
            &self.vertex_buffer,
            bytemuck::cast_slice(&geom.vertices),
        );
        write_staged_buffer(
            &mut self.staging_belt,
            encoder,
            &self.primitive_buffer,
            bytemuck::cast_slice(primitives),
        );
        write_staged_buffer(
            &mut self.staging_belt,
            encoder,
            &self.colors_buffer,
            bytemuck::cast_slice(colors),
        );
        write_staged_buffer(
            &mut self.staging_belt,
            encoder,
            &self.gradients_buffer,
            bytemuck::cast_slice(gradients),
        );
        write_staged_buffer(
            &mut self.staging_belt,
            encoder,
            &self.materials_buffer,
            bytemuck::cast_slice(materials),
        );
        write_staged_buffer(
            &mut self.staging_belt,
            encoder,
            &self.transforms_buffer,
            bytemuck::cast_slice(transforms),
        );

        self.index_count = geom.indices.len() as u64;
    }

    pub(crate) fn render_primitive_batches(&mut self, batches: &mut [PrimitiveBatch<'_>]) {
        if batches.is_empty() {
            return;
        }

        if self.should_render_capture_target() {
            self.render_primitive_batches_segmented(batches);
            return;
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Primitive Batch Encoder"),
            });

        if !self.pending_clear {
            self.stencil_renderer.encode_clear(&mut encoder);
            self.pending_clear = true;
        }

        for batch in batches {
            self.write_buffers(&mut batch.buffers, &mut encoder);

            let mut plans = Vec::new();
            for segment in &batch.segments {
                let stencil_sync = if self
                    .stencil_renderer
                    .has_stack_change(segment.stencil_depth, segment.clips.len())
                {
                    self.stencil_renderer.prepare_stencil_stack_sync(
                        &self.device,
                        segment.stencil_depth,
                        &segment.clips,
                        self.globals,
                    )
                } else {
                    stencil::PreparedStencilSync::default()
                };
                let stencil_reference = self.stencil_renderer.clip_depth();
                let scissor = physical_scissor_rect(
                    segment.scissor,
                    self.globals.dpr,
                    self.globals.origin,
                    self.surface_config.width,
                    self.surface_config.height,
                );
                plans.push(PrimitiveBatchRenderPlan {
                    alpha_mask: segment.alpha_mask,
                    stencil_sync,
                    stencil_reference,
                    scissor,
                    index_start: segment.index_start,
                    index_count: segment.index_count,
                });
            }

            let has_work = plans.iter().any(|plan| {
                !plan.stencil_sync.is_empty() || (plan.scissor.is_some() && plan.index_count > 0)
            });
            if !has_work {
                continue;
            }

            let load_op = self.take_color_load_op();
            self.ensure_active_frame();
            {
                let screen_texture = self.current_color_write_view();
                let stencil_texture = self.stencil_renderer.stencil_view_clone();
                let depth_stencil_attachment = Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &stencil_texture,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                });
                let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Primitive Batch Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &screen_texture,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });

                for plan in &plans {
                    if !plan.stencil_sync.is_empty() {
                        self.stencil_renderer.encode_prepared_stencil_sync(
                            &mut render_pass,
                            &plan.stencil_sync,
                            true,
                        );
                    }

                    let Some(scissor) = plan.scissor else {
                        continue;
                    };
                    if plan.index_count == 0 {
                        continue;
                    }
                    render_pass.set_pipeline(self.pipeline.as_ref());
                    render_pass.set_bind_group(0, &self.bind_group, &[]);
                    render_pass.set_bind_group(2, &self.empty_mesh_page.bind_group, &[]);
                    render_pass.set_bind_group(3, &self.batch_transform_bind_group, &[]);
                    render_pass.set_bind_group(
                        1,
                        self.alpha_masks.bind_group(plan.alpha_mask),
                        &[],
                    );
                    render_pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    render_pass.set_stencil_reference(plan.stencil_reference);
                    render_pass.set_index_buffer(self.index_buffer.slice(..), IndexFormat::Uint16);
                    render_pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                    render_pass.draw_indexed(
                        plan.index_start..plan.index_start + plan.index_count,
                        0,
                        0..1,
                    );
                }
            }
        }

        self.enqueue_staged_command_buffer(encoder);
    }

    fn render_primitive_batches_segmented(&mut self, batches: &mut [PrimitiveBatch<'_>]) {
        if batches.is_empty() {
            return;
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Primitive Batch Encoder"),
            });

        if !self.pending_clear {
            self.stencil_renderer.encode_clear(&mut encoder);
            self.pending_clear = true;
        }

        for batch in batches {
            self.write_buffers(&mut batch.buffers, &mut encoder);

            let mut segment_index = 0;
            while segment_index < batch.segments.len() {
                let segment = &batch.segments[segment_index];
                if self
                    .stencil_renderer
                    .has_stack_change(segment.stencil_depth, segment.clips.len())
                {
                    let prepared = self.stencil_renderer.prepare_stencil_stack_sync(
                        &self.device,
                        segment.stencil_depth,
                        &segment.clips,
                        self.globals,
                    );
                    self.stencil_renderer
                        .encode_stencil_pass(&mut encoder, &prepared);
                }
                let stencil_reference = self.stencil_renderer.clip_depth();
                let run_start = segment_index;
                segment_index += 1;
                while segment_index < batch.segments.len() {
                    let next = &batch.segments[segment_index];
                    if self
                        .stencil_renderer
                        .has_stack_change(next.stencil_depth, next.clips.len())
                    {
                        break;
                    }
                    segment_index += 1;
                }
                let drawable_segments: Vec<_> = batch.segments[run_start..segment_index]
                    .iter()
                    .filter_map(|segment| {
                        physical_scissor_rect(
                            segment.scissor,
                            self.globals.dpr,
                            self.globals.origin,
                            self.surface_config.width,
                            self.surface_config.height,
                        )
                        .map(|scissor| (segment, scissor))
                    })
                    .collect();
                if drawable_segments.is_empty() {
                    continue;
                }
                let load_op = self.take_color_load_op();
                self.ensure_active_frame();
                {
                    let screen_texture = self.surface_color_write_view();
                    let (stencil_texture, _) = self.stencil_renderer.get_stencil();
                    let depth_stencil_attachment = Some(wgpu::RenderPassDepthStencilAttachment {
                        view: stencil_texture,
                        depth_ops: None,
                        stencil_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                    });
                    let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Primitive Batch Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: screen_texture,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    render_pass.set_pipeline(self.pipeline.as_ref());
                    render_pass.set_bind_group(0, &self.bind_group, &[]);
                    render_pass.set_bind_group(2, &self.empty_mesh_page.bind_group, &[]);
                    render_pass.set_bind_group(3, &self.batch_transform_bind_group, &[]);
                    render_pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    render_pass.set_stencil_reference(stencil_reference);
                    render_pass.set_index_buffer(self.index_buffer.slice(..), IndexFormat::Uint16);
                    for (segment, scissor) in &drawable_segments {
                        render_pass.set_bind_group(
                            1,
                            self.alpha_masks.bind_group(segment.alpha_mask),
                            &[],
                        );
                        render_pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                        render_pass.draw_indexed(
                            segment.index_start..segment.index_start + segment.index_count,
                            0,
                            0..1,
                        );
                    }
                }

                if self.should_render_capture_target() {
                    self.ensure_capture_target();
                    let capture_load_op = self.take_capture_color_load_op(load_op);
                    let capture_target = self.capture_target.as_ref().unwrap();
                    let capture_texture = capture_target.color_write_view();
                    let (stencil_texture, _) = self.stencil_renderer.get_stencil();
                    let depth_stencil_attachment = Some(wgpu::RenderPassDepthStencilAttachment {
                        view: stencil_texture,
                        depth_ops: None,
                        stencil_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                    });
                    let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Primitive Batch Screenshot Mirror Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: capture_texture,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: capture_load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    render_pass.set_pipeline(self.pipeline.as_ref());
                    render_pass.set_bind_group(0, &self.bind_group, &[]);
                    render_pass.set_bind_group(2, &self.empty_mesh_page.bind_group, &[]);
                    render_pass.set_bind_group(3, &self.batch_transform_bind_group, &[]);
                    render_pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    render_pass.set_stencil_reference(stencil_reference);
                    render_pass.set_index_buffer(self.index_buffer.slice(..), IndexFormat::Uint16);
                    for (segment, scissor) in &drawable_segments {
                        render_pass.set_bind_group(
                            1,
                            self.alpha_masks.bind_group(segment.alpha_mask),
                            &[],
                        );
                        render_pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
                        render_pass.draw_indexed(
                            segment.index_start..segment.index_start + segment.index_count,
                            0,
                            0..1,
                        );
                    }
                }
            }
        }

        self.enqueue_staged_command_buffer(encoder);
    }

    fn ensure_active_frame(&mut self) {
        if self.active_frame.is_none() {
            let (texture, surface) = match &self.target {
                RenderTarget::Surface(target) => {
                    let surface = target.get_current_texture().unwrap();
                    (surface.texture.clone(), Some(surface))
                }
                RenderTarget::Texture(texture) => (
                    texture
                        .as_ref()
                        .expect("configured compositor output")
                        .clone(),
                    None,
                ),
            };
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.active_frame = Some(ActiveFrame {
                view,
                texture,
                surface,
                color_resolve: ColorResolve::default(),
                transparent_clear: Cell::new(false),
            });
        }
    }

    fn take_color_load_op(&mut self) -> wgpu::LoadOp<wgpu::Color> {
        self.color_load_op(true)
    }

    fn color_load_op(&mut self, drawing: bool) -> wgpu::LoadOp<wgpu::Color> {
        if let Some(target) = self
            .retained_surfaces
            .as_mut()
            .and_then(|s| s.stack.last_mut())
        {
            return if std::mem::replace(&mut target.initialized, true) {
                wgpu::LoadOp::Load
            } else {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            };
        }
        if self.share_surface_samples && self.multisampled_target.get().is_none() {
            if self.pending_clear && self.source_domain.is_none() {
                if drawing || self.clear_color != wgpu::Color::TRANSPARENT {
                    self.acquire_surface_samples();
                }
            } else {
                // A partial draw after a transparent clear must start with
                // fresh zeroed storage, never a prior user's stale samples.
                self.shared_samples.take();
            }
        }
        if std::mem::take(&mut self.pending_clear) {
            wgpu::LoadOp::Clear(self.clear_color)
        } else {
            wgpu::LoadOp::Load
        }
    }

    #[allow(dead_code)]
    pub(crate) fn render_image(&mut self, image: &Image, transform: Transform2D, rect: Box2D) {
        let clear_target = std::mem::take(&mut self.pending_clear);
        self.ensure_active_frame();
        let screen_texture = self.surface_color_write_view();
        self.texture_renderer.render_image(
            &self.device,
            &self.queue,
            screen_texture,
            None,
            &self.globals_buffer,
            &self.stencil_renderer,
            clear_target,
            self.clear_color,
            &image.rgba,
            image.pixel_width,
            transform,
            rect,
        );
        if self.should_render_capture_target() {
            self.ensure_capture_target();
            let capture_clear_target = self.take_capture_clear_target(clear_target);
            let capture_target = self.capture_target.as_ref().unwrap();
            let capture_texture = capture_target.color_write_view();
            self.texture_renderer.render_image(
                &self.device,
                &self.queue,
                capture_texture,
                None,
                &self.globals_buffer,
                &self.stencil_renderer,
                capture_clear_target,
                self.clear_color,
                &image.rgba,
                image.pixel_width,
                transform,
                rect,
            );
        }
    }

    pub(crate) fn clear(&mut self) {
        if let Some(commands) = self.stencil_renderer.clear_commands(&self.device) {
            self.enqueue_command_buffer(commands);
        }
        self.pending_clear = true;
    }

    pub(crate) fn set_scene_lighting(&mut self, lighting: GpuSceneLighting) {
        self.queue
            .write_buffer(&self.lighting_buffer, 0, bytemuck::bytes_of(&lighting));
    }

    pub(crate) fn ensure_frame_cleared(&mut self) {
        if !self.pending_clear {
            self.clear();
        }
    }

    pub(crate) fn finish_frame(&mut self) {
        if self.pending_clear {
            let load_op = self.color_load_op(false);
            self.ensure_active_frame();
            let transparent = load_op == wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
            // A fresh multisampled attachment loads as transparent zero. Clearing the
            // resolved destination directly preserves that agreement for the first
            // real draw, including another draw before this frame is presented.
            let frame = self.active_frame.as_ref().unwrap();
            let screen_texture = if transparent && self.multisampled_target.get().is_none() {
                &frame.view
            } else {
                self.surface_color_write_view()
            };
            // A clear through resident samples also resolves to an empty tile.
            // Any later surface draw resets this flag before presentation.
            frame.transparent_clear.set(transparent);
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Render Encoder"),
                });

            {
                let _r = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Render Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: screen_texture,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
            if self.should_render_capture_target() {
                if transparent {
                    self.ensure_capture_output();
                } else {
                    self.ensure_capture_target();
                }
                let capture_load_op = self.take_capture_color_load_op(load_op);
                let capture_target = self.capture_target.as_ref().unwrap();
                let capture_texture = capture_target.color_write_view();
                let _r = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Screenshot Mirror Clear Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: capture_texture,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: capture_load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
            self.enqueue_command_buffer(encoder.finish());
        }

        // Resolve any writes still pending after the last draw or a clear-only
        // frame before presentation and screenshot copies consume the pixels.
        let resolve_surface = self.multisampled_target.get().is_some()
            && self
                .active_frame
                .as_ref()
                .is_some_and(|f| f.color_resolve.needs_resolve());
        let resolve_mirror = self.should_render_capture_target()
            && self.capture_target.as_ref().is_some_and(|t| {
                t.multisampled_target.is_some() && t.color_resolve.needs_resolve()
            });
        if resolve_surface || resolve_mirror {
            let mut encoder = self.take_retained_encoder();
            if resolve_surface {
                let frame = self.active_frame.as_ref().unwrap();
                frame.color_resolve.encode(
                    &mut encoder,
                    &frame.view,
                    self.multisampled_target.get(),
                );
            }
            if resolve_mirror {
                self.capture_target
                    .as_ref()
                    .unwrap()
                    .resolve_color(&mut encoder);
            }
            self.retained_encoder = Some(encoder);
        }
        self.capture_surface_for_pending_requests();
        self.report_memory_diagnostics();
    }

    fn report_memory_diagnostics(&mut self) {
        let Some(diagnostics) = &mut self.memory_diagnostics else {
            return;
        };
        diagnostics.frames += 1;
        if diagnostics.frames != 1 && diagnostics.frames % 120 != 0 {
            return;
        }
        let (groups, scratch, capture_stack) = self
            .retained_surfaces
            .as_ref()
            .map(capture::RetainedSurfaces::memory_totals)
            .unwrap_or_default();
        let (alpha_count, alpha_bytes, alpha_buffer_bytes, alpha_allocations, alpha_replacements) =
            self.alpha_masks.memory_totals();
        let mut output = TextureMemory::default();
        if let RenderTarget::Texture(Some(texture)) = &self.target {
            output.add(texture);
        }
        if let Some(target) = self.multisampled_target.get() {
            output.add(target.texture());
        }
        let buffers: u64 = [
            &self.globals_buffer,
            &self.vertex_buffer,
            &self.index_buffer,
            &self.primitive_buffer,
            &self.transforms_buffer,
            &self.colors_buffer,
            &self.gradients_buffer,
            &self.materials_buffer,
            &self.lighting_buffer,
        ]
        .into_iter()
        .map(wgpu::Buffer::size)
        .sum();
        // Pipeline counts are context-wide, repeated on each backend line; do
        // not sum them across backend IDs sharing the same context identity.
        println!("[PaxGpuMemory] backend={} context={} encoded_frames={} width={} height={} retained_textures={} retained_bytes={} scratch_textures={} scratch_bytes={} capture_stack={} alpha_textures={} alpha_bytes={} alpha_buffer_bytes={} capture_allocations={} capture_replacements={} scratch_allocations={} alpha_allocations={} alpha_replacements={} output_textures={} output_bytes={} main_buffer_bytes={} pending_commands={} pending_screenshots={} completed_screenshots={} vector_pipelines={} texture_pipelines={} stencil_pipelines={} logical_storage_only=true",
            diagnostics.id, Rc::as_ptr(&self.context) as usize, diagnostics.frames,
            self.surface_config.width, self.surface_config.height,
            groups.count, groups.bytes, scratch.count, scratch.bytes, capture_stack,
            alpha_count, alpha_bytes, alpha_buffer_bytes, diagnostics.capture_allocations,
            diagnostics.capture_replacements, diagnostics.scratch_allocations,
            alpha_allocations, alpha_replacements, output.count, output.bytes, buffers,
            self.pending_command_buffers.len(), self.pending_capture_ids.len(),
            self.completed_captures.lock().unwrap().len(),
            self.context.vector_pipelines.borrow().len(), self.context.texture_pipelines.borrow().len(),
            self.context.stencil_pipelines.borrow().len());
    }

    pub(crate) fn present_queued_frame(&mut self) {
        if let Some(screen_surface) = self.active_frame.take() {
            self.last_output_clear = screen_surface.transparent_clear.get();
            self.output_revision = self
                .output_revision
                .checked_add(1)
                .expect("surface publication revision exhausted");
            debug_assert!(
                self.multisampled_target.get().is_none() || !screen_surface.color_resolve.needs_resolve(),
                "presentation must follow the frame's color resolve"
            );
            self.finish_shared_surface_samples();
            if let Some(surface) = screen_surface.surface {
                surface.present();
                #[cfg(target_arch = "wasm32")]
                if let Some(lease) = &mut self.browser_canvas {
                    lease.present(screen_surface.transparent_clear.get());
                    record_browser_surface_event(&lease.canvas, "first-submit");
                    if std::mem::take(&mut self.image_trace_pending) {
                        record_browser_surface_event(&lease.canvas, "image-content-submit");
                    }
                }
            }
        }
    }

    pub(crate) fn trace_image_event(
        &mut self,
        event: &str,
        node: u32,
        path: &str,
        version: u64,
        bytes: usize,
    ) {
        #[cfg(target_arch = "wasm32")]
        if let Some(lease) = &self.browser_canvas {
            let canvas = &lease.canvas;
            if canvas.get_attribute("data-surface-trace").as_deref() != Some("1") {
                return;
            }
            let _ = canvas.set_attribute("data-image-node", &node.to_string());
            let _ = canvas.set_attribute("data-image-path", path);
            let _ = canvas.set_attribute("data-image-version", &version.to_string());
            let _ = canvas.set_attribute("data-image-bytes", &bytes.to_string());
            // Temporary PAX-1014 experiment accounting, consumed only by the local harness.
            let _ = canvas.set_attribute(
                "data-image-residency-bytes",
                &self.context.image_textures.borrow().retained_bytes().to_string(),
            );
            record_browser_surface_event(canvas, event);
            for name in [
                "data-image-node",
                "data-image-path",
                "data-image-version",
                "data-image-bytes",
            ] {
                let _ = canvas.remove_attribute(name);
            }
            self.image_trace_pending |= event == "image-draw-ready";
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (event, node, path, version, bytes);
    }

    pub(crate) fn present(&mut self) {
        self.finish_frame();
        self.submit_pending_commands();
        self.present_queued_frame();
    }

    fn surface_color_write_view(&self) -> &TextureView {
        let frame = self
            .active_frame
            .as_ref()
            .expect("active frame should exist after acquisition");
        // A draw can follow finish_frame before this drawable is presented.
        frame.transparent_clear.set(false);
        // A prepared tile can go its entire lifetime without a color pass.
        // A nested capture may have changed the logical domain; match the actual output.
        let multisampled = (self.sample_count > 1).then(|| {
            self.multisampled_target.get_or_init(|| {
                create_multisampled_framebuffer(
                    &self.device, &frame.texture, self.sample_count, &self.attachment_uses,
                )
            })
        });
        frame.color_resolve.write_view(&frame.view, multisampled)
    }

    fn current_color_write_view(&self) -> TextureView {
        if let Some(target) = self.retained_surfaces.as_ref().and_then(|s| s.stack.last()) {
            return target.color_write_view().clone();
        }
        self.surface_color_write_view().clone()
    }

    fn surface_supports_copy_src(&self) -> bool {
        self.surface_config.usage.contains(TextureUsages::COPY_SRC)
    }

    fn should_render_capture_target(&self) -> bool {
        self.retained_surfaces
            .as_ref()
            .is_none_or(|s| s.stack.is_empty())
            && !self.surface_supports_copy_src()
            && !self.pending_capture_ids.is_empty()
    }

    fn ensure_capture_target(&mut self) {
        self.ensure_capture_output();
        if self.sample_count > 1 {
            if let Some(target) = self.capture_target.as_mut() {
                target.multisampled_target.get_or_insert_with(|| {
                    create_multisampled_framebuffer(
                        &self.device,
                        target.color.texture(),
                        self.sample_count,
                        &self.attachment_uses,
                    )
                });
            }
        }
    }

    fn ensure_capture_output(&mut self) {
        if self.surface_supports_copy_src() || self.capture_target.is_some() {
            return;
        }

        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Surface Screenshot Mirror"),
            size: wgpu::Extent3d {
                width: self.surface_config.width.max(1),
                height: self.surface_config.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.surface_config.format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[self.surface_config.format],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.capture_target = Some(CaptureTarget {
            color: Attachment::new(texture, view, &self.attachment_uses),
            parent_domain: None,
            multisampled_target: None,
            initialized: false,
            color_resolve: ColorResolve::default(),
        });
    }

    fn take_capture_color_load_op(
        &mut self,
        screen_load_op: wgpu::LoadOp<wgpu::Color>,
    ) -> wgpu::LoadOp<wgpu::Color> {
        let Some(capture_target) = self.capture_target.as_mut() else {
            return screen_load_op;
        };
        if matches!(screen_load_op, wgpu::LoadOp::Clear(_)) {
            capture_target.initialized = true;
            return screen_load_op;
        }
        if !capture_target.initialized {
            capture_target.initialized = true;
            return wgpu::LoadOp::Clear(self.clear_color);
        }
        screen_load_op
    }

    fn take_capture_clear_target(&mut self, screen_clear_target: bool) -> bool {
        let Some(capture_target) = self.capture_target.as_mut() else {
            return screen_clear_target;
        };
        if screen_clear_target || !capture_target.initialized {
            capture_target.initialized = true;
            return true;
        }
        false
    }

    fn capture_surface_for_pending_requests(&mut self) {
        let capture_ids = std::mem::take(&mut self.pending_capture_ids);
        if capture_ids.is_empty() {
            return;
        }

        let source_texture = if self.surface_supports_copy_src() {
            let Some(active_frame) = self.active_frame.as_ref() else {
                return;
            };
            &active_frame.texture
        } else {
            let Some(capture_target) = self.capture_target.as_ref() else {
                return;
            };
            capture_target.color.retain_for_submission();
            capture_target.color.texture()
        };
        let width = self.surface_config.width.max(1);
        let height = self.surface_config.height.max(1);
        let surface_format = self.surface_config.format;
        let unpadded_bytes_per_row = width as usize * 4;
        let padded_bytes_per_row =
            unpadded_bytes_per_row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        let readback_size = padded_bytes_per_row * height as usize;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Surface Screenshot Readback"),
            size: readback_size as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Surface Screenshot Encoder"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: source_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row as u32),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let completed_captures = Arc::clone(&self.completed_captures);
        let readback_for_callback = readback.clone();
        // The copy may be submitted later as part of a multi-surface frame. Mapping now would
        // make the buffer unavailable to that copy when its command buffer reaches the queue.
        encoder.map_buffer_on_submit(&readback, wgpu::MapMode::Read, .., move |result| {
            if let Err(err) = result {
                log::warn!("failed to map surface screenshot readback buffer: {err}");
                return;
            }

            let mapped = readback_for_callback.slice(..).get_mapped_range();
            let mut rgba = vec![0; unpadded_bytes_per_row * height as usize];
            for row in 0..height as usize {
                let src_start = row * padded_bytes_per_row;
                let dst_start = row * unpadded_bytes_per_row;
                rgba[dst_start..dst_start + unpadded_bytes_per_row]
                    .copy_from_slice(&mapped[src_start..src_start + unpadded_bytes_per_row]);
            }
            if matches!(
                surface_format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            ) {
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
            }
            drop(mapped);
            readback_for_callback.unmap();

            let capture = CapturedFrame {
                width,
                height,
                rgba,
            };
            match completed_captures.lock() {
                Ok(mut completed) => {
                    for request_id in capture_ids {
                        completed.insert(request_id, capture.clone());
                    }
                }
                Err(err) => {
                    log::warn!(
                        "failed to store surface screenshot readback result: {:?}",
                        err
                    );
                }
            }
        });
        self.enqueue_command_buffer(encoder.finish());
        self.needs_device_poll = true;
    }
}

fn select_sample_count(
    surface_format_features: TextureFormatFeatureFlags,
    stencil_format_features: TextureFormatFeatureFlags,
) -> u32 {
    [4, 2]
        .into_iter()
        .find(|count| {
            surface_format_features.sample_count_supported(*count)
                && surface_format_features.contains(TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE)
                && stencil_format_features.sample_count_supported(*count)
        })
        .unwrap_or(1)
}

fn aligned_cpu_buffers(
    buffers: &mut CpuBuffers,
) -> (
    Vec<GpuVertex>,
    Vec<u16>,
    Vec<GpuPrimitive>,
    Vec<GpuTransform>,
    Vec<GpuColor>,
    Vec<GpuGradient>,
    Vec<GpuMaterial>,
) {
    let CpuBuffers {
        geometry,
        primitives,
        transforms,
        colors,
        gradients,
        materials,
        mesh_paints: _,
    } = buffers;
    let mut indices = geometry.indices.clone();
    let mut vertices = geometry.vertices.clone();
    let mut primitives = primitives.clone();
    let mut transforms = transforms.clone();
    let mut colors = colors.clone();
    let mut gradients = gradients.clone();
    let mut materials = materials.clone();

    const ALIGNMENT: usize = 16;
    if primitives.is_empty() {
        primitives.push(GpuPrimitive::default());
    }
    if transforms.is_empty() {
        transforms.push(GpuTransform::default());
    }
    if colors.is_empty() {
        colors.push(GpuColor::default());
    }
    if gradients.is_empty() {
        gradients.push(GpuGradient::default());
    }
    if materials.is_empty() {
        materials.push(GpuMaterial::default());
    }
    while indices.len() * std::mem::size_of::<u16>() % ALIGNMENT != 0 {
        indices.push(0);
        indices.push(0);
        indices.push(0);
    }
    while vertices.len() * std::mem::size_of::<GpuVertex>() % ALIGNMENT != 0 {
        vertices.push(GpuVertex::default());
    }
    while primitives.len() * std::mem::size_of::<GpuPrimitive>() % ALIGNMENT != 0 {
        primitives.push(GpuPrimitive::default());
    }
    while transforms.len() * std::mem::size_of::<GpuTransform>() % ALIGNMENT != 0 {
        transforms.push(GpuTransform::default());
    }
    while colors.len() * std::mem::size_of::<GpuColor>() % ALIGNMENT != 0 {
        colors.push(GpuColor::default());
    }
    while gradients.len() * std::mem::size_of::<GpuGradient>() % ALIGNMENT != 0 {
        gradients.push(GpuGradient::default());
    }
    while materials.len() * std::mem::size_of::<GpuMaterial>() % ALIGNMENT != 0 {
        materials.push(GpuMaterial::default());
    }

    (
        vertices, indices, primitives, transforms, colors, gradients, materials,
    )
}

fn aligned_geometry_buffers(buffers: &CpuBuffers) -> (Vec<GpuVertex>, Vec<u16>) {
    let mut vertices = buffers.geometry.vertices.clone();
    let mut indices = buffers.geometry.indices.clone();

    const ALIGNMENT: usize = 16;
    while indices.len() * std::mem::size_of::<u16>() % ALIGNMENT != 0 {
        indices.push(0);
        indices.push(0);
        indices.push(0);
    }
    while vertices.len() * std::mem::size_of::<GpuVertex>() % ALIGNMENT != 0 {
        vertices.push(GpuVertex::default());
    }

    (vertices, indices)
}

fn aligned_pod_slice<T: Default + Clone + Pod>(slice: &[T]) -> Vec<T> {
    let mut aligned = slice.to_vec();

    const ALIGNMENT: usize = 16;
    if aligned.is_empty() {
        aligned.push(T::default());
    }
    while aligned.len() * std::mem::size_of::<T>() % ALIGNMENT != 0 {
        aligned.push(T::default());
    }

    aligned
}

fn transformed_corners(rect: &Box2D, transform: &Transform2D) -> [[f32; 2]; 4] {
    let min = rect.min;
    let max = rect.max;
    let corners = [
        crate::Point2D::new(min.x, min.y),
        crate::Point2D::new(max.x, min.y),
        crate::Point2D::new(min.x, max.y),
        crate::Point2D::new(max.x, max.y),
    ];
    [
        transform.transform_point(corners[0]).to_array(),
        transform.transform_point(corners[1]).to_array(),
        transform.transform_point(corners[2]).to_array(),
        transform.transform_point(corners[3]).to_array(),
    ]
}

#[derive(Debug)]
pub(crate) struct CpuBuffers {
    pub geometry: VertexBuffers<GpuVertex, u16>,
    pub primitives: Vec<GpuPrimitive>,
    pub transforms: Vec<GpuTransform>,
    pub colors: Vec<GpuColor>,
    pub gradients: Vec<GpuGradient>,
    pub mesh_paints: Vec<mesh_paint::MeshInput>,
    pub materials: Vec<GpuMaterial>,
}

impl CpuBuffers {
    #[allow(dead_code)]
    pub(crate) fn reset(&mut self) {
        let CpuBuffers {
            geometry,
            primitives,
            transforms,
            colors,
            gradients,
            mesh_paints,
            materials,
        } = self;
        geometry.vertices.clear();
        geometry.indices.clear();
        primitives.clear();
        colors.clear();
        gradients.clear();
        mesh_paints.clear();
        materials.clear();
        // leave the identity transform at the start
        transforms.truncate(1);
    }
}

#[cfg(test)]
mod shader_tests {
    #[test]
    fn alpha_mask_shaders_parse_and_validate() {
        for source in [
            concat!(
                include_str!("radial_gradient.wgsl"),
                "\n",
                include_str!("alpha_mask.wgsl")
            ),
            include_str!("alpha_blur.wgsl"),
            include_str!("alpha_capture.wgsl"),
            include_str!("textures.wgsl"),
        ] {
            let module = naga::front::wgsl::parse_str(source).expect("alpha shader parses");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .expect("alpha shader validates");
        }
    }
    #[test]
    fn transform_abi_matches_geometry_and_stencil_shaders() {
        let size = std::mem::size_of::<super::data::GpuTransform>();
        assert_eq!(size, if cfg!(feature = "3d") { 176 } else { 32 });
        let page_size = size * super::transform_pages::TRANSFORMS_PER_PAGE;
        assert!(page_size <= 15 * 1024);
        for source in [
            super::geometry_shader_source(super::VectorUniformCapacity::Full),
            super::geometry_shader_source(super::VectorUniformCapacity::Compact),
            super::geometry_shader_source_with_depth(super::VectorUniformCapacity::Full, true),
            super::geometry_shader_source_with_depth(super::VectorUniformCapacity::Compact, true),
            super::stencil_shader_source(),
        ] {
            let module = naga::front::wgsl::parse_str(&source).unwrap();
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
            for (name, expected) in [("Transform", size), ("Transforms", page_size)] {
                let ty = module
                    .types
                    .iter()
                    .find(|(_, ty)| ty.name.as_deref() == Some(name))
                    .unwrap()
                    .1;
                let naga::TypeInner::Struct { span, .. } = ty.inner else {
                    panic!("expected a struct")
                };
                assert_eq!(span as usize, expected, "{name}");
            }
        }
    }

    #[test]
    fn vector_uniform_capacity_covers_all_tables() {
        use super::VectorUniformCapacity::{Compact, Full};
        assert_eq!(super::MAX_BATCH_PRIMITIVES, super::MAX_BATCH_COLORS);
        assert_eq!(super::MAX_BATCH_PRIMITIVES, super::MAX_BATCH_MATERIALS);
        for counts in [(0, 0, 0), (1, 1, 1), (32, 32, 32)] {
            assert_eq!(
                super::VectorUniformCapacity::for_counts(counts.0, counts.1, counts.2),
                Compact
            );
        }
        for counts in [(33, 1, 1), (1, 33, 1), (1, 1, 33), (512, 512, 512)] {
            assert_eq!(
                super::VectorUniformCapacity::for_counts(counts.0, counts.1, counts.2),
                Full
            );
        }
    }

    #[test]
    fn geometry_uniform_tiers_match_shader_abi_and_downlevel_limits() {
        use super::{data::*, VectorUniformCapacity};
        for capacity in [VectorUniformCapacity::Compact, VectorUniformCapacity::Full] {
            let module = naga::front::wgsl::parse_str(&super::geometry_shader_source(capacity))
                .expect("geometry shader should parse");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .expect("geometry shader should validate");
            assert_eq!(capacity.primitive_bank_bytes() % 256, 0);
            assert_eq!(capacity.material_bank_bytes() % 256, 0);
            assert_eq!(
                capacity.material_bank_bytes() as usize * 2,
                capacity.entries() * std::mem::size_of::<GpuMaterial>()
            );
            for (name, expected) in [
                ("Material", std::mem::size_of::<GpuMaterial>()),
                (
                    "Primitives",
                    capacity.entries() / 2 * std::mem::size_of::<GpuPrimitive>(),
                ),
                (
                    "Colors",
                    capacity.entries() * std::mem::size_of::<GpuColor>(),
                ),
                ("Materials", capacity.material_bank_bytes() as usize),
            ] {
                let ty = module
                    .types
                    .iter()
                    .find(|(_, ty)| ty.name.as_deref() == Some(name))
                    .unwrap()
                    .1;
                let naga::TypeInner::Struct { span, .. } = ty.inner else {
                    panic!("expected a struct")
                };
                assert_eq!(span as usize, expected, "{capacity:?} {name}");
                assert!(expected <= 16 * 1024);
            }
        }
    }
}

#[derive(Clone)]
/// Decoded RGBA image data ready for upload as a GPU texture.
pub struct Image {
    pub rgba: Vec<u8>,
    pub pixel_width: u32,
    pub pixel_height: u32,
}
