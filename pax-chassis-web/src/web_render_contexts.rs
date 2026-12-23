use std::pin::Pin;

use crate::browser_surface_policy::{BrowserSurfacePolicy, WebSurfacePolicy};
use crate::installed_surfaces::{InstalledSurface, InstalledSurfaces};
use pax_runtime::api::RenderContext;
use pax_runtime::engine::layer_surface::{LayerSurfaceEntry, LayerSurfaceLayout, LayerSurfaceSize};
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use web_sys::{Document, HtmlCanvasElement, Window};

#[cfg(test)]
use crate::surface_metrics::projected_surface_metrics;
use crate::surface_metrics::{installed_surface_metrics, SurfaceMetrics};

fn trace_surface(canvas: &HtmlCanvasElement, event: &str) {
    #[cfg(target_arch = "wasm32")]
    pax_gpu::render_backend::record_browser_surface_event(canvas, event);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (canvas, event);
}

struct LayerCanvasTarget {
    key: String,
    host_signature: String,
    canvas: HtmlCanvasElement,
    origin_x: f32,
    origin_y: f32,
    replay_priority: i32,
    active: bool,
    surface: SurfaceMetrics,
}

fn initial_backing_needs_resize(actual: (u32, u32), requested: &LayerSurfaceSize) -> bool {
    actual != (requested.surface_width, requested.surface_height)
}

fn report_density_fallback(
    canvas: &HtmlCanvasElement,
    surface: &SurfaceMetrics,
    max_surface_dimension: u32,
) {
    const ATTRIBUTE: &str = "data-pax-resolution-fallback";
    // Ignore normal subpixel-to-integer rounding. A real allocation clamp is
    // inspectable on the canvas and logged once per changed fallback, not frame.
    if surface.density_clamped {
        let detail = format!(
            "actual={:.3}x{:.3};limit={max_surface_dimension}",
            surface.dpr[0], surface.dpr[1],
        );
        if canvas.get_attribute(ATTRIBUTE).as_deref() != Some(detail.as_str()) {
            log::warn!(
                "render backend: canvas {} reduced resolution to fit a hard surface limit ({})",
                canvas.id(),
                detail,
            );
            let _ = canvas.set_attribute(ATTRIBUTE, &detail);
        }
    } else if canvas.has_attribute(ATTRIBUTE) {
        let _ = canvas.remove_attribute(ATTRIBUTE);
    }
}

/// Renderer selected and initialized before application state or templates mount.
/// Prepare outside an `ApplicationInstance` enter guard: WebGPU initialization awaits JavaScript.
pub struct PreparedWebRenderer {
    pub(crate) policy: WebSurfacePolicy,
    pub(crate) installed: InstalledSurfaces,
    pub(crate) renderer: Box<dyn RenderContext>,
    pub(crate) family: std::rc::Rc<WebRendererFamily>,
    pub(crate) hold: bool,
    pub(crate) loading: Option<pax_runtime::api::loading::LoadingController>,
}

// One device/resource service, with independent retained scene/layer state.
pub(crate) struct WebRendererFamily {
    solids_prepared: std::cell::Cell<bool>,
    trace_surfaces: bool,
    window: Window,
    policy: WebSurfacePolicy,
    gpu: std::rc::Rc<futures_util::lock::Mutex<Option<pax_gpu::render_backend::SharedGpuContext>>>,
}

impl WebRendererFamily {
    pub(crate) fn prepare_loader_pipeline(&self, engine: &pax_runtime::PaxEngine) {
        let Some(gpu) = self.gpu.try_lock().and_then(|slot| slot.clone()) else {
            return;
        };
        if self.policy.browser.mac_safari_webgpu()
            && !self.solids_prepared.get()
            && engine.runtime_context.saw_opaque_mesh()
        {
            self.solids_prepared.set(gpu.warm_solid_pipelines());
        } else {
            engine.warm_loader_pass(&gpu);
        }
    }

    pub(crate) fn fenced_submission(&self) -> Option<u64> {
        self.gpu
            .try_lock()?
            .as_ref()
            .map(|gpu| gpu.fenced_submission())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn submission_wake(
        &self,
        serial: u64,
        callback: js_sys::Function,
    ) -> Option<futures_util::future::AbortHandle> {
        let gpu = self.gpu.try_lock()?;
        let (ready, cancel) =
            futures_util::future::abortable(gpu.as_ref()?.wait_for_submission(serial));
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(true) = ready.await {
                if let Err(error) = callback.call0(&JsValue::NULL) {
                    log::error!("submission wake scheduling failed: {error:?}");
                }
            }
        });
        Some(cancel)
    }

    pub(crate) fn completed_through(&self, serial: u64) -> bool {
        self.gpu.try_lock().is_some_and(|slot| {
            slot.as_ref()
                .is_some_and(|gpu| gpu.completed_through(serial))
        })
    }
}

impl PreparedWebRenderer {
    pub fn hold_presentation(mut self) -> Self {
        self.hold = true;
        self
    }
    pub fn loading(mut self) -> Self {
        self.loading = Some(pax_runtime::api::loading::LoadingController::new());
        self
    }
    fn scene(family: std::rc::Rc<WebRendererFamily>) -> Self {
        let policy = family.policy.clone();
        let installed: InstalledSurfaces = Default::default();
        let renderer: Box<dyn RenderContext> = if policy.browser.use_cpu_fallback() {
            Box::new(get_cpu_render_context(
                family.window.clone(),
                policy.clone(),
                installed.clone(),
            ))
        } else {
            Box::new(get_gpu_render_context(
                family.window.clone(),
                policy.clone(),
                installed.clone(),
                family.gpu.clone(),
                family.trace_surfaces,
            ))
        };
        Self {
            policy,
            installed,
            renderer,
            family,
            hold: false,
            loading: None,
        }
    }
}

thread_local! {
    static RENDERER_FAMILY: std::rc::Rc<futures_util::lock::Mutex<std::rc::Weak<WebRendererFamily>>> = Default::default();
}

/// Whether decorative hover effects should wait for a steady pointer.
/// This hint does not affect pointer events or cursor updates.
pub fn prefer_hover_dwell() -> bool {
    RENDERER_FAMILY.with(|slot| {
        slot.try_lock()
            .and_then(|family| family.upgrade())
            .is_some_and(|family| family.policy.browser.prefer_hover_dwell())
    })
}

/// Select WebGPU or Vello CPU for this session. Automatic selection falls back
/// when adapter/device initialization fails. `?pax_renderer=cpu|gpu|auto` can
/// override selection for testing; an explicitly requested GPU must initialize.
pub async fn prepare_renderer() -> Result<PreparedWebRenderer, JsValue> {
    let family_slot = RENDERER_FAMILY.with(Clone::clone);
    let mut family_slot = family_slot.lock().await;
    if let Some(family) = family_slot.upgrade() {
        return Ok(PreparedWebRenderer::scene(family));
    }
    use pax_gpu::render_backend::{RenderBackend, RenderConfig};
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("missing browser window"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("missing browser document"))?;
    let params = web_sys::UrlSearchParams::new_with_str(&window.location().search()?)?;
    let requested = params.get("pax_renderer").unwrap_or_else(|| "auto".into());
    let mut browser = BrowserSurfacePolicy::detect(&window);
    match requested.as_str() {
        "auto" => {
            if cfg!(feature = "cpu") {
                browser.select_cpu(true);
            }
        }
        "cpu" => browser.select_cpu(true),
        "gpu" => browser.select_cpu(false),
        _ => return Err(JsValue::from_str("pax_renderer must be auto, cpu, or gpu")),
    }
    let probe = document
        .create_element("canvas")?
        .dyn_into::<HtmlCanvasElement>()?;
    let mut shared = None;
    let mut limit = 2048;
    if !browser.use_cpu_fallback() {
        // Probe the application's actual target before choosing the GPU family.
        // A direct DOM swap chain alone cannot establish bitmap presentation.
        probe.set_attribute("data-pax-bitmap-front", "")?;
        match RenderBackend::to_canvas_with_context(
            probe.clone(),
            RenderConfig::new(false, 1, 1, [1.0, 1.0])
                .with_multisampling(browser.allow_multisampling())
                .with_browser_premultiplied_alpha(true),
            None,
        )
        .await
        {
            Ok((backend, context)) => {
                limit = backend.max_surface_dimension();
                shared = Some(context);
            }
            Err(error) if requested == "gpu" => {
                return Err(JsValue::from_str(&format!(
                    "WebGPU initialization failed: {error}"
                )))
            }
            Err(error) => {
                log::warn!("WebGPU initialization failed; selecting Vello CPU: {error}");
                browser.select_cpu(true);
            }
        }
    }
    let policy = WebSurfacePolicy::new(browser);
    policy.observe_backend_limit(limit);
    let family = std::rc::Rc::new(WebRendererFamily {
        solids_prepared: std::cell::Cell::new(false),
        trace_surfaces: params.has("pax_surface_trace"),
        window,
        policy,
        gpu: std::rc::Rc::new(futures_util::lock::Mutex::new(shared)),
    });
    *family_slot = std::rc::Rc::downgrade(&family);
    Ok(PreparedWebRenderer::scene(family))
}

struct WebCpuSurface {
    canvas: HtmlCanvasElement,
    context: web_sys::CanvasRenderingContext2d,
}

impl WebCpuSurface {
    fn new(canvas: HtmlCanvasElement) -> Self {
        let context = canvas
            .get_context("2d")
            .expect("create CPU presentation context")
            .expect("Canvas2D pixel presentation unavailable")
            .dyn_into::<web_sys::CanvasRenderingContext2d>()
            .expect("Canvas2D context");
        Self { canvas, context }
    }
}

impl pax_runtime::vello_render_context::CpuSurface for WebCpuSurface {
    fn configure(&mut self, size: (u32, u32)) {
        if self.canvas.width() != size.0 {
            self.canvas.set_width(size.0);
        }
        if self.canvas.height() != size.1 {
            self.canvas.set_height(size.1);
        }
        mark_canvas_configured(&self.canvas);
    }

    fn present(&mut self, rgba: &[u8], width: u32, height: u32, origin: (u32, u32)) {
        let image = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(rgba),
            width,
            height,
        )
        .expect("CPU framebuffer dimensions");
        self.context
            .put_image_data(&image, f64::from(origin.0), f64::from(origin.1))
            .expect("present CPU framebuffer");
        trace_surface(&self.canvas, "first-submit");
    }
}

fn get_cpu_render_context(
    window: Window,
    policy: WebSurfacePolicy,
    installed: InstalledSurfaces,
) -> impl RenderContext {
    use pax_runtime::vello_render_context::{CpuLayerRenderer, CpuLayerTarget, CpuRenderer};

    CpuRenderer::new(move |layer| {
        let document = window.document().unwrap();
        let policy = policy.clone();
        let targets = query_layer_canvas_targets(
            &installed,
            &document,
            layer,
            policy.max_surface_dimension(layer),
            policy.browser.defer_transient_root_host_surfaces(layer),
        );
        let layout = layer_surface_layout_from_targets(targets.iter());
        let renderers = targets
            .into_iter()
            .map(|target| {
                let entry = layer_surface_entry_from_target(&target);
                let surface = WebCpuSurface::new(target.canvas.clone());
                CpuLayerRenderer::new(
                    target.key.clone(),
                    target.host_signature.clone(),
                    surface,
                    &entry,
                )
            })
            .collect();
        let layout_provider: Box<dyn Fn() -> LayerSurfaceLayout> = Box::new({
            let document = document.clone();
            let installed = installed.clone();
            move || {
                build_layer_surface_layout(
                    &installed,
                    &document,
                    layer,
                    policy.max_surface_dimension(layer),
                    policy.browser.defer_transient_root_host_surfaces(layer),
                )
            }
        });

        (
            CpuLayerTarget::new(renderers, layout.active),
            layout_provider,
        )
    })
}

fn get_gpu_render_context(
    window: Window,
    policy: WebSurfacePolicy,
    installed: InstalledSurfaces,
    browser_context: std::rc::Rc<
        futures_util::lock::Mutex<Option<pax_gpu::render_backend::SharedGpuContext>>,
    >,
    trace_surfaces: bool,
) -> impl RenderContext {
    let surface_policy = policy.browser;
    use pax_gpu::{
        render_backend::{RenderBackend, RenderConfig},
        Transform2D, WgpuRenderer,
    };
    use pax_runtime::pax_gpu_render_context::{LayerRenderer, LayerTarget, PaxGpuRenderer};
    // Every browser canvas in this chassis can use the same WebGPU device.
    // Keep it across cold-row eviction; pixel textures still have weak cache ownership.
    // The async mutex prevents concurrent first rows from each creating a device.
    let priority_document = window.document().unwrap();
    let priority_installed = installed.clone();
    let viewport_plan = installed.clone();
    let scratch_plan = installed.clone();
    let renderer = PaxGpuRenderer::new(move |layer, request| {
        let window = window.clone();
        let surface_policy = surface_policy;
        let policy = policy.clone();
        let installed = installed.clone();
        let browser_context = browser_context.clone();
        Box::pin(async move {
            let document = window.document().unwrap();
            // Waiting for a shared context is not permission to retain stale
            // urgency. Select from the latest committed plan after the await.
            let waiting_since = trace_surfaces.then(web_time::Instant::now);
            let mut browser_context = browser_context.lock().await;
            let context_wait = waiting_since.map(|start| start.elapsed().as_secs_f64() * 1000.0);
            let current_priority = installed.borrow().initialization_priority(None, |s| {
                unowned_installed_canvas(&document, s, trace_surfaces)
            });
            let initial_targets = query_layer_canvas_targets(
                &installed,
                &document,
                layer,
                surface_policy
                    .effective_max_surface_dimension(layer, request.max_surface_dimension),
                surface_policy.defer_transient_root_host_surfaces(layer),
            );
            let mut renderers = Vec::with_capacity(initial_targets.len());
            let mut backend_limit = request.max_surface_dimension;
            // Only committed targets enter this factory. Revalidate assignment
            // identity after this await and after asynchronous GPU creation.
            let mut shared_context = browser_context.clone().or(request.shared_context.clone());
            for target in initial_targets
                .iter()
                .filter(|target| request.needs_surface(&target.key, &target.host_signature))
                .filter(|target| {
                    target.active
                        && target.replay_priority <= current_priority
                        && current_priority != i32::MAX
                })
                .take(1)
            {
                // Earlier surfaces can await device creation. A later canvas in this
                // snapshot may have been reassigned while we were suspended.
                if canvas_host_signature(&target.canvas) != target.host_signature {
                    trace_surface(&target.canvas, "stale-initialization-rejected");
                    continue;
                }
                if !request.needs_surface(&target.key, &target.host_signature) {
                    continue;
                }
                // The lock covers a layer request. Only the target selected
                // after the await can be associated with that wait.
                if let Some(ms) = context_wait {
                    let attr = "data-surface-context-wait-ms";
                    let _ = target.canvas.set_attribute(attr, &ms.to_string());
                    trace_surface(&target.canvas, "initialization-selected");
                    let _ = target.canvas.remove_attribute(attr);
                }
                // The backend syncs backing dimensions after acquiring the lease.
                // Redundant DOM width/height writes reset even an equal-sized canvas.
                let scroller_host = layer != 0 && target.host_signature.starts_with("scroller:");
                let (backend, context) = match RenderBackend::to_canvas_with_context(
                    target.canvas.clone(),
                    RenderConfig::new(
                        false,
                        target.surface.surface_width,
                        target.surface.surface_height,
                        target.surface.dpr,
                    )
                    .with_multisampling(surface_policy.allow_multisampling())
                    .with_reduced_attachment_memory(surface_policy.reduce_attachment_memory())
                    .with_capture_scratch_reuse_threshold(if scroller_host {
                        surface_policy.capture_scratch_reuse_threshold()
                    } else {
                        None
                    })
                    .with_browser_premultiplied_alpha(true),
                    shared_context.clone(),
                )
                .await
                {
                    Ok(backend) => backend,
                    Err(err) => {
                        trace_surface(&target.canvas, "initialization-failed");
                        log::warn!(
                            "failed to create browser render backend for layer {} tile {}: {}",
                            layer,
                            target.key,
                            err
                        );
                        return None;
                    }
                };
                trace_surface(&target.canvas, "initialization-complete");
                browser_context.get_or_insert_with(|| context.clone());
                shared_context.get_or_insert(context);

                if canvas_host_signature(&target.canvas) != target.host_signature {
                    trace_surface(&target.canvas, "stale-initialization-rejected");
                    // The lease stays with `backend` until it is dropped here;
                    // never publish a late result into a retired assignment.
                    continue;
                }

                mark_canvas_configured(&target.canvas);
                if trace_surfaces {
                    trace_surface(&target.canvas, "configuration-acknowledged");
                }
                let mut renderer = WgpuRenderer::new(backend);
                let ipad = surface_policy.ipad_safari_webgpu();
                let bitmap_front = target.canvas.has_attribute("data-pax-bitmap-front");
                let scroller = bitmap_front && scroller_host;
                if scroller && surface_policy.share_scroller_samples() {
                    renderer.enable_shared_surface_samples();
                }
                renderer.set_surface_transform(Transform2D::from_array([
                    1.0,
                    0.0,
                    0.0,
                    1.0,
                    -target.origin_x,
                    -target.origin_y,
                ]));
                backend_limit = backend_limit.min(renderer.max_surface_dimension());
                policy.observe_backend_limit(backend_limit);
                let mut tile = LayerRenderer::new(
                    target.key.clone(),
                    target.host_signature.clone(),
                    renderer,
                    target.origin_x,
                    target.origin_y,
                    target.surface.logical_width,
                    target.surface.logical_height,
                    target.surface.surface_width,
                    target.surface.surface_height,
                    target.surface.dpr,
                );
                if ipad && scroller {
                    tile.track_return_repaints(target.replay_priority <= 0);
                } else if scroller
                    && (surface_policy.desktop_chrome_webgpu()
                        || surface_policy.mac_safari_webgpu())
                {
                    tile.track_neighbor_repaints(target.replay_priority <= 0);
                }
                // Keep direct canvases (including the loader) and visible
                // scroller tiles funded through their first animation.
                if release_first_draw(
                    layer,
                    target.replay_priority,
                    &target.host_signature,
                    ipad && bitmap_front,
                ) {
                    tile.release_initial_scratch(layer != 0);
                }
                renderers.push(tile);
            }
            drop(browser_context);

            let effective_max_surface_dimension =
                surface_policy.effective_max_surface_dimension(layer, backend_limit);
            let resize_provider = Box::pin({
                let document = document.clone();
                let installed = installed.clone();
                move || {
                    build_layer_surface_layout(
                        &installed,
                        &document,
                        layer,
                        effective_max_surface_dimension,
                        surface_policy.defer_transient_root_host_surfaces(layer),
                    )
                }
            }) as Pin<Box<dyn Fn() -> LayerSurfaceLayout>>;
            let layout = resize_provider();
            // Browser-owned scroller layers can intentionally shed every canvas target while they
            // are well outside the viewport. Keep an empty target alive here so later layout syncs
            // can rehydrate the renderer instead of treating "no surfaces right now" as fatal.
            let mut target =
                LayerTarget::new(renderers, layout.active).with_incremental_initialization();
            for renderer in target.renderers_mut() {
                let Some(surface) = layout
                    .surfaces
                    .iter()
                    .find(|surface| renderer.matches_surface(surface))
                else {
                    continue;
                };
                renderer
                    .renderer_mut()
                    .set_surface_transform(Transform2D::from_array([
                        1.0,
                        0.0,
                        0.0,
                        1.0,
                        -surface.origin_x,
                        -surface.origin_y,
                    ]));
                // Async creation may overlap a real geometry change. Reconcile that
                // change, but do not discard the constructor's correctly sized backing.
                let gpu = renderer.renderer_mut();
                if initial_backing_needs_resize(gpu.surface_size(), &surface.surface) {
                    gpu.resize_surface(
                        surface.surface.surface_width as f32,
                        surface.surface.surface_height as f32,
                    );
                }
                renderer.renderer_mut().set_viewport(
                    surface.surface.logical_width,
                    surface.surface.logical_height,
                    surface.surface.dpr,
                );
                renderer.sync_layout_metadata(surface);
            }
            Some((target, resize_provider))
        })
    })
    .with_surface_content_preparation()
    .with_first_loader_row_images(surface_policy.desktop_firefox_webgpu())
    .with_idle_surface_scratch_budget(surface_policy.idle_surface_scratch_budget())
    .with_borrowed_surface_scratch_policy(move |layer, key| {
        scratch_plan.borrow().surface_borrows_scratch(layer, key)
    })
    .with_layer_viewport_exclusion(move |layer| viewport_plan.borrow().layer_outside_viewport(layer))
    .with_layer_initialization_priority(move |layer| {
        priority_installed
            .borrow()
            .initialization_priority(Some(layer), |s| {
                unowned_installed_canvas(&priority_document, s, trace_surfaces)
            })
    });
    if surface_policy.reclaim_scroller_scratch() {
        renderer.with_early_scratch_release(|host| host.starts_with("scroller:"))
    } else {
        renderer
    }
}

fn unowned_installed_canvas(
    document: &Document,
    surface: &InstalledSurface,
    trace_surfaces: bool,
) -> bool {
    // Reject owned canvases before resolving the generation and physical host.
    let Some(element) = document.get_element_by_id(&surface.id) else {
        return false;
    };
    if element
        .get_attribute("data-pax-surface-owners")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
        != 0
    {
        return false;
    }
    let Some(canvas) = element.dyn_ref::<HtmlCanvasElement>() else {
        return false;
    };
    if !matches_installation(canvas, surface) {
        return false;
    }
    // A priority scan can inspect a lease many times before dispatch.
    if trace_surfaces {
        let attr = "data-surface-considered-generation";
        if canvas.get_attribute(attr).as_deref() != Some(surface.generation.as_str()) {
            let _ = canvas.set_attribute(attr, &surface.generation);
            trace_surface(canvas, "initialization-considered");
        }
    }
    true
}

fn matches_installation(canvas: &HtmlCanvasElement, surface: &InstalledSurface) -> bool {
    canvas.get_attribute("data-surface-generation").as_deref() == Some(surface.generation.as_str())
        && canvas_host_owner_signature(canvas) == surface.host_signature
        && canvas.parent_element().is_some()
}

fn query_layer_canvas_targets(
    installed: &InstalledSurfaces,
    document: &Document,
    layer: usize,
    max_surface_dimension: u32,
    defer_transient_root_host_surfaces: bool,
) -> Vec<LayerCanvasTarget> {
    let registry = installed.borrow();
    let mut targets: Vec<_> = registry
        .surfaces
        .iter()
        .filter(|s| s.layer_id == layer)
        .filter_map(|s| {
            let canvas: HtmlCanvasElement = document.get_element_by_id(&s.id)?.dyn_into().ok()?;
            if !matches_installation(&canvas, s) {
                return None;
            }
            if defer_transient_root_host_surfaces
                && canvas
                    .parent_element()?
                    .get_attribute("data-role")
                    .is_none()
            {
                return None;
            }
            // A backend limit may have changed since planning. Wait for the
            // policy-revision replan rather than install a different size.
            if s.backing_width > max_surface_dimension || s.backing_height > max_surface_dimension {
                return None;
            }
            let surface = installed_surface_metrics(
                s.width,
                s.height,
                [s.backing_width, s.backing_height],
                s.density_clamped,
            );
            report_density_fallback(&canvas, &surface, max_surface_dimension);
            Some(LayerCanvasTarget {
                key: s.key.clone(),
                // matches_installation validated both fields against the physical
                // lease in this same synchronous selection.
                host_signature: canvas_assignment_signature(
                    &canvas,
                    &s.host_signature,
                    &s.generation,
                ),
                canvas,
                origin_x: s.left as f32,
                origin_y: s.top as f32,
                replay_priority: s.replay_priority,
                active: s.active,
                surface,
            })
        })
        .collect();
    targets.sort_by_key(|target| target.replay_priority);
    targets
}

fn build_layer_surface_layout(
    installed: &InstalledSurfaces,
    document: &Document,
    layer: usize,
    max_surface_dimension: u32,
    defer_transient_root_host_surfaces: bool,
) -> LayerSurfaceLayout {
    crate::installed_surfaces::layer_layout(
        installed,
        layer,
        max_surface_dimension,
        defer_transient_root_host_surfaces,
        || {
            let targets = query_layer_canvas_targets(
                installed,
                document,
                layer,
                max_surface_dimension,
                defer_transient_root_host_surfaces,
            );
            layer_surface_layout_from_targets(targets.iter())
        },
    )
}

fn layer_surface_layout_from_targets<'a>(
    targets: impl IntoIterator<Item = &'a LayerCanvasTarget>,
) -> LayerSurfaceLayout {
    let mut active = false;
    let surfaces = targets
        .into_iter()
        .map(|target| {
            active |= target.active;
            layer_surface_entry_from_target(target)
        })
        .collect();
    LayerSurfaceLayout { surfaces, active }
}

fn layer_surface_entry_from_target(target: &LayerCanvasTarget) -> LayerSurfaceEntry {
    LayerSurfaceEntry {
        key: target.key.clone(),
        host_signature: target.host_signature.clone(),
        origin_x: target.origin_x,
        origin_y: target.origin_y,
        replay_priority: target.replay_priority,
        surface: LayerSurfaceSize {
            logical_width: target.surface.logical_width,
            logical_height: target.surface.logical_height,
            surface_width: target.surface.surface_width,
            surface_height: target.surface.surface_height,
            dpr: target.surface.dpr,
        },
    }
}

// Configuration and submission are separate states. The host must not repeatedly
// repair a placeholder while initialization is queued. GPU callers acknowledge
// only after revalidating the assignment following asynchronous creation.
fn mark_canvas_configured(canvas: &HtmlCanvasElement) {
    if let Some(generation) = canvas.get_attribute("data-surface-generation") {
        let _ = canvas.set_attribute("data-surface-configured-generation", &generation);
    }
}

thread_local! {
    static CANVAS_GENERATIONS: (js_sys::WeakMap, std::cell::Cell<u32>) =
        (js_sys::WeakMap::new(), std::cell::Cell::new(0));
}

fn canvas_host_signature(canvas: &HtmlCanvasElement) -> String {
    canvas_assignment_signature(
        canvas,
        &canvas_host_owner_signature(canvas),
        &canvas
            .get_attribute("data-surface-generation")
            .unwrap_or_default(),
    )
}

fn canvas_assignment_signature(canvas: &HtmlCanvasElement, owner: &str, lease: &str) -> String {
    let generation = CANVAS_GENERATIONS.with(|(generations, next)| {
        let object: &js_sys::Object = canvas.unchecked_ref();
        if let Some(generation) = generations.get(object).as_f64() {
            return generation;
        }
        let generation = next
            .get()
            .checked_add(1)
            .expect("canvas generation exhausted");
        next.set(generation);
        generations.set(object, &JsValue::from_f64(generation as f64));
        generation as f64
    });
    format!("{owner}|surface:{generation}|lease:{lease}")
}

fn release_first_draw(layer: usize, rank: i32, assignment: &str, bitmap_front: bool) -> bool {
    bitmap_front
        && ((layer == 0 && assignment.starts_with("root|surface:"))
            || (layer > 0 && rank > 0 && assignment.starts_with("scroller:")))
}

fn canvas_host_owner_signature(canvas: &HtmlCanvasElement) -> String {
    let parent = canvas.parent_element();
    let role = parent.as_ref().and_then(|p| p.get_attribute("data-role"));
    if role.as_deref() == Some("scroller-canvas-host") {
        // The plan and native overlay can be on different revisions. Check
        // the physical parent again after asynchronous GPU initialization.
        return parent
            .and_then(|p| p.get_attribute("data-scroller-id"))
            .map_or_else(String::new, |id| format!("scroller:{id}"));
    }
    if let Some(signature) = canvas.get_attribute("data-host-signature") {
        if !signature.is_empty() && !signature.starts_with("scroller:") {
            return signature;
        }
    }
    if let (Some(role), Some(id)) = (
        &role,
        parent
            .as_ref()
            .and_then(|p| p.get_attribute("data-scroller-id")),
    ) {
        return format!("{role}:{id}");
    }
    role.or_else(|| {
        parent
            .as_ref()
            .and_then(|node| node.get_attribute("pax_id"))
    })
    .or_else(|| parent.as_ref().and_then(|node| node.get_attribute("class")))
    .unwrap_or_default()
}

#[cfg(test)]
mod density_tests {
    use super::*;

    #[test]
    fn initial_release_requires_a_private_root_or_offscreen_scroller_tile() {
        let root = "root|surface:12|lease:7";
        let scroll = "scroller:42|surface:13|lease:9";
        assert!(release_first_draw(0, -1, root, true));
        assert!(!release_first_draw(0, -1, root, false));
        assert!(!release_first_draw(1, 1, root, true));
        assert!(release_first_draw(1, 1, scroll, true));
        assert!(!release_first_draw(1, 0, scroll, true));
        assert!(!release_first_draw(1, 1, scroll, false));
    }

    #[test]
    fn initial_backing_reconciliation_uses_physical_not_logical_geometry() {
        let mut requested = LayerSurfaceSize {
            logical_width: 128.0,
            logical_height: 64.0,
            surface_width: 256,
            surface_height: 128,
            dpr: [2.0, 2.0],
        };
        assert!(!initial_backing_needs_resize((256, 128), &requested));
        requested.logical_width = 256.0;
        requested.dpr[0] = 1.0;
        assert!(!initial_backing_needs_resize((256, 128), &requested));
        // A changed installed plan after the async boundary still resizes either axis.
        requested.surface_width = 512;
        assert!(initial_backing_needs_resize((256, 128), &requested));
        requested.surface_width = 256;
        requested.surface_height = 256;
        assert!(initial_backing_needs_resize((256, 128), &requested));
        assert!(!initial_backing_needs_resize((256, 256), &requested));
    }

    #[test]
    fn carousel_tiles_match_screen_density() {
        for dpr in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let surface = projected_surface_metrics(1248.0, 534.0, [dpr; 2], 4096);
            assert_eq!(surface.surface_width, (1248.0 * dpr).ceil() as u32);
            assert_eq!(surface.surface_height, (534.0 * dpr).ceil() as u32);
            assert!((surface.dpr[0] as f64 - dpr).abs() < 0.002);
            assert!((surface.dpr[1] as f64 - dpr).abs() < 0.002);
        }
    }

    #[test]
    fn fractional_logical_bounds_only_round_to_physical_pixels() {
        let surface = projected_surface_metrics(73.8181, 534.25, [2.0; 2], 4096);
        assert_eq!((surface.surface_width, surface.surface_height), (148, 1069));
        assert_eq!(surface.logical_width, 73.8181_f32);
        assert_eq!(surface.logical_height, 534.25);
        assert!(!surface.density_clamped);
        let tiny = projected_surface_metrics(0.6, 0.6, [2.0; 2], 4096);
        assert!(!tiny.density_clamped);
    }

    #[test]
    fn hard_limits_remain_a_bounded_last_resort() {
        let surface = projected_surface_metrics(3000.0, 600.0, [3.0; 2], 2048);
        assert_eq!(
            (surface.surface_width, surface.surface_height),
            (2048, 1800)
        );
        assert!(surface.dpr[0] < 1.0);
        assert_eq!(surface.dpr[1], 3.0);
        assert!(surface.density_clamped);
        // Smaller tiles restore density, rather than retaining a degraded mode.
        let tile = projected_surface_metrics(682.0, 600.0, [3.0; 2], 2048);
        assert_eq!((tile.surface_width, tile.surface_height), (2046, 1800));
        assert_eq!(tile.dpr, [3.0, 3.0]);
        assert!(!tile.density_clamped);
    }
}
