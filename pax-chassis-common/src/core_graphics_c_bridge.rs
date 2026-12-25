#![allow(non_snake_case)] //Non-snake-case is used here to help denote foreign structs, e.g. from Swift via C

extern crate core;

use std::cell::RefCell;
#[cfg(feature = "designtime")]
use std::ffi::c_char;
use std::ffi::{c_void, CStr};
use std::mem::{transmute, ManuallyDrop};
use std::pin::Pin;
use std::rc::Rc;

use crate::native_interrupt::NativeInterruptDispatcher;
use flexbuffers::DeserializationError;
#[cfg(any(target_os = "ios", target_os = "macos"))]
use pax_gpu::render_backend::{RenderBackend, RenderConfig, SharedGpuContext};
#[cfg(any(target_os = "ios", target_os = "macos"))]
use pax_gpu::{Transform2D, WgpuRenderer, NATIVE_VECTOR_RESOURCE_CACHE_BYTES};
use pax_runtime::api::RenderContext;
#[cfg(any(target_os = "ios", target_os = "macos"))]
use pax_runtime::engine::layer_surface::{LayerSurfaceEntry, LayerSurfaceLayout, LayerSurfaceSize};
use pax_runtime::engine::layer_tiling::{scroller_canvas_plan_with_policy, ScrollerTilingPolicy};
#[cfg(any(target_os = "ios", target_os = "macos"))]
use pax_runtime::pax_gpu_render_context::{LayerRenderer, LayerTarget, PaxGpuRenderer};
use pax_runtime::PaxEngine;
#[cfg(feature = "designtime")]
use serde::Deserialize;
use serde::Serialize;

#[cfg(feature = "designtime")]
use pax_designtime::{AppRevisionActivationStatus, DesigntimeManager};
#[cfg(feature = "designtime")]
use pax_runtime::designtime_support::{
    apply_designtime_replace_node_subtemplate, apply_designtime_userland_reload,
    build_designtime_inspect_tree_payload, build_designtime_ray_cast_payload,
    build_designtime_selector_query_payload,
};
//Re-export all native message types; used by Swift via FFI.
//Note that any types exposed by pax_message must ALSO be added to `PaxCartridge.h`
//in order to be visible to Swift
pub use pax_message::*;

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[derive(Clone)]
struct SurfaceRegistration {
    key: String,
    host_signature: String,
    origin_x: f32,
    origin_y: f32,
    replay_priority: i32,
    logical_width: f32,
    logical_height: f32,
    surface_width: u32,
    surface_height: u32,
    dpr: [f32; 2],
    layer_ptr: *mut c_void,
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[derive(Default)]
struct LayerSurfaceLayoutData {
    active: bool,
    surfaces: Vec<SurfaceRegistration>,
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[derive(Default)]
struct LayerSurfaceRegistry {
    layers: Vec<LayerSurfaceLayoutData>,
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
impl LayerSurfaceRegistry {
    fn begin_frame(&mut self, layer_count: usize) {
        if self.layers.len() < layer_count {
            self.layers
                .resize_with(layer_count, LayerSurfaceLayoutData::default);
        }
        for layer in &mut self.layers {
            layer.active = false;
            layer.surfaces.clear();
        }
    }

    fn set_layer_active(&mut self, layer_id: usize, active: bool) {
        if self.layers.len() <= layer_id {
            self.layers
                .resize_with(layer_id + 1, LayerSurfaceLayoutData::default);
        }
        if let Some(layer) = self.layers.get_mut(layer_id) {
            layer.active = active;
        }
    }

    fn register_surface(&mut self, layer_id: usize, surface: SurfaceRegistration) {
        if self.layers.len() <= layer_id {
            self.layers
                .resize_with(layer_id + 1, LayerSurfaceLayoutData::default);
        }
        if let Some(layer) = self.layers.get_mut(layer_id) {
            layer.surfaces.push(surface);
        }
    }

    fn layout_for_layer(&self, layer_id: usize) -> LayerSurfaceLayout {
        let Some(layer) = self.layers.get(layer_id) else {
            return LayerSurfaceLayout {
                surfaces: Vec::new(),
                active: false,
            };
        };
        let surfaces = layer
            .surfaces
            .iter()
            .map(|surface| LayerSurfaceEntry {
                key: surface.key.clone(),
                host_signature: surface.host_signature.clone(),
                origin_x: surface.origin_x,
                origin_y: surface.origin_y,
                replay_priority: surface.replay_priority,
                surface: LayerSurfaceSize {
                    logical_width: surface.logical_width,
                    logical_height: surface.logical_height,
                    surface_width: surface.surface_width,
                    surface_height: surface.surface_height,
                    dpr: surface.dpr,
                },
            })
            .collect();
        LayerSurfaceLayout {
            surfaces,
            active: layer.active,
        }
    }

    fn registrations_for_layer(&self, layer_id: usize) -> Vec<SurfaceRegistration> {
        self.layers
            .get(layer_id)
            .map(|layer| layer.surfaces.clone())
            .unwrap_or_default()
    }
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
pub struct AppleRenderContext {
    renderer: PaxGpuRenderer,
    registry: Rc<RefCell<LayerSurfaceRegistry>>,
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
impl AppleRenderContext {
    fn new() -> Self {
        let registry = Rc::new(RefCell::new(LayerSurfaceRegistry::default()));
        let registry_factory = Rc::clone(&registry);
        let renderer = PaxGpuRenderer::new(move |layer, request| {
            let registry = Rc::clone(&registry_factory);
            Box::pin(async move {
                let initial_layout = registry.borrow().layout_for_layer(layer);
                let registrations: Vec<_> = registry
                    .borrow()
                    .registrations_for_layer(layer)
                    .into_iter()
                    .filter(|surface| request.needs_surface(&surface.key, &surface.host_signature))
                    .collect();
                if registrations.is_empty() {
                    let layout_provider: Pin<Box<dyn Fn() -> LayerSurfaceLayout>> = Box::pin({
                        let registry = Rc::clone(&registry);
                        move || registry.borrow().layout_for_layer(layer)
                    });
                    let target = LayerTarget::new(Vec::new(), initial_layout.active);
                    return Some((target, layout_provider));
                }

                let mut renderers = Vec::with_capacity(registrations.len());
                let mut shared_context: Option<SharedGpuContext> = request.shared_context;
                for surface in registrations {
                    if surface.layer_ptr.is_null() {
                        log::warn!(
                            "skipping render backend for layer {} tile {}: nil layer pointer",
                            layer,
                            surface.key
                        );
                        return None;
                    }
                    let (backend, context) = match unsafe {
                        RenderBackend::to_core_animation_layer_with_context(
                            surface.layer_ptr,
                            RenderConfig::new(
                                false,
                                surface.surface_width,
                                surface.surface_height,
                                surface.dpr,
                            ),
                            shared_context.clone(),
                        )
                    }
                    .await
                    {
                        Ok(backend) => backend,
                        Err(err) => {
                            log::warn!(
                                "failed to create render backend for layer {} tile {}: {}",
                                layer,
                                surface.key,
                                err
                            );
                            return None;
                        }
                    };
                    shared_context.get_or_insert(context);

                    let mut renderer = WgpuRenderer::new(backend);
                    renderer
                        .set_vector_resource_cache_max_bytes(NATIVE_VECTOR_RESOURCE_CACHE_BYTES);
                    renderer.set_surface_transform(Transform2D::from_array([
                        1.0,
                        0.0,
                        0.0,
                        1.0,
                        -surface.origin_x,
                        -surface.origin_y,
                    ]));
                    renderer.resize_surface(
                        surface.surface_width as f32,
                        surface.surface_height as f32,
                    );
                    renderer.set_viewport(
                        surface.logical_width,
                        surface.logical_height,
                        surface.dpr,
                    );
                    renderers.push(LayerRenderer::new(
                        surface.key,
                        surface.host_signature,
                        renderer,
                        surface.origin_x,
                        surface.origin_y,
                        surface.logical_width,
                        surface.logical_height,
                        surface.surface_width,
                        surface.surface_height,
                        surface.dpr,
                    ));
                }

                let layout_provider: Pin<Box<dyn Fn() -> LayerSurfaceLayout>> = Box::pin({
                    let registry = Rc::clone(&registry);
                    move || registry.borrow().layout_for_layer(layer)
                });
                let target = LayerTarget::new(renderers, initial_layout.active);
                Some((target, layout_provider))
            })
        });
        Self { renderer, registry }
    }

    fn registry(&self) -> Rc<RefCell<LayerSurfaceRegistry>> {
        Rc::clone(&self.registry)
    }

    fn renderer_mut(&mut self) -> &mut PaxGpuRenderer {
        &mut self.renderer
    }
}

#[cfg(target_os = "ios")]
pub fn native_scroller_tiling_policy() -> ScrollerTilingPolicy {
    let mut policy = ScrollerTilingPolicy::default();
    // iOS has not shown browser-style uninit pressure on native Metal surfaces in the stress bed.
    // Prefer fewer/larger surfaces and a tight warm band to reduce replay work on constrained
    // mobile GPUs.
    policy.target_tile_backing_dimension = 4096.0;
    policy.max_tile_backing_width = Some(4096.0);
    policy.max_tile_backing_height = Some(4096.0);
    policy.max_tile_backing_area = Some(4096.0 * 4096.0);
    policy.prewarm_viewport_pad_x_multiplier = 0.5;
    policy.prewarm_viewport_pad_y_multiplier = 0.5;
    policy.prewarm_viewport_pad_min_x = 384.0;
    policy.prewarm_viewport_pad_min_y = 384.0;
    policy.max_surfaces_per_layer = Some(12);
    policy
}

#[cfg(target_os = "macos")]
pub fn native_scroller_tiling_policy() -> ScrollerTilingPolicy {
    let mut policy = ScrollerTilingPolicy::default();
    // Large native macOS windows at 2x DPR can become two-dimensional tile grids if the backing
    // target is too small. That increases replay pressure and makes freshly-retargeted tiles
    // visible before replay catches up, even on slow scrolls. Keep tiles large enough to cover
    // common full-width windows with a single column.
    policy.target_tile_backing_dimension = 4096.0;
    policy.max_tile_backing_width = Some(4096.0);
    policy.max_tile_backing_height = Some(4096.0);
    policy.max_tile_backing_area = Some(4096.0 * 4096.0);
    policy.prewarm_viewport_pad_x_multiplier = 0.5;
    policy.prewarm_viewport_pad_y_multiplier = 0.5;
    policy.prewarm_viewport_pad_min_x = 384.0;
    policy.prewarm_viewport_pad_min_y = 384.0;
    policy.max_surfaces_per_layer = Some(12);
    policy
}

fn native_surface_tiling_policy(
    mut policy: ScrollerTilingPolicy,
    dpr: f64,
) -> ScrollerTilingPolicy {
    // Apple SurfaceManager allocates every drawable at the current screen scale.
    // Keep the native allocation floor explicit, matching the shared planner's
    // screen-density rule even when a caller supplies a different policy floor.
    policy.min_untiled_render_dpr = policy.min_untiled_render_dpr.max(dpr.max(1.0));
    policy
}

#[cfg(all(test, any(target_os = "ios", target_os = "macos")))]
mod surface_tests;

fn serialize_message_queue(messages: Vec<NativeMessage>) -> *mut NativeMessageQueue {
    let wrapped_queue = MessageQueue { messages };
    let mut serializer = flexbuffers::FlexbufferSerializer::new();

    wrapped_queue.serialize(&mut serializer).unwrap();

    let data_buffer = serializer.take_buffer();
    let length = data_buffer.len();
    let leaked_data: ManuallyDrop<Box<[u8]>> = ManuallyDrop::new(data_buffer.into_boxed_slice());

    unsafe {
        transmute(Box::new(NativeMessageQueue {
            data_ptr: Box::into_raw(ManuallyDrop::into_inner(leaked_data)),
            length: length as u64,
        }))
    }
}

fn serialize_payload<T: Serialize>(payload: &T) -> *mut NativeMessageQueue {
    let mut serializer = flexbuffers::FlexbufferSerializer::new();
    payload.serialize(&mut serializer).unwrap();
    let data_buffer = serializer.take_buffer();
    let length = data_buffer.len();
    let leaked_data: ManuallyDrop<Box<[u8]>> = ManuallyDrop::new(data_buffer.into_boxed_slice());
    unsafe {
        transmute(Box::new(NativeMessageQueue {
            data_ptr: Box::into_raw(ManuallyDrop::into_inner(leaked_data)),
            length: length as u64,
        }))
    }
}

/// Container data structure for PaxEngine, aggregated to support passing across C bridge
#[repr(C)] //Exposed to Swift via PaxCartridge.h
pub struct PaxEngineContainer {
    pub _engine: *mut PaxEngine,
    pub interrupt_dispatcher: NativeInterruptDispatcher,
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    pub _render_context: *mut AppleRenderContext,
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    pub _render_target: *mut c_void,
    #[cfg(feature = "designtime")]
    pub userland_definition_to_instance_traverser:
        Box<dyn pax_runtime::cartridge::DefinitionToInstanceTraverser>,
    #[cfg(feature = "designtime")]
    pub designtime_manager: Rc<RefCell<DesigntimeManager>>,
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn ensure_render_context(container: &mut PaxEngineContainer) -> &mut AppleRenderContext {
    if container._render_context.is_null() {
        container._render_context = Box::into_raw(Box::new(AppleRenderContext::new()));
    }
    unsafe { &mut *container._render_context }
}

#[derive(Serialize)]
struct InspectTreePayload {
    status: String,
    node_count: Option<usize>,
    tree_json: Option<String>,
    error: Option<String>,
}

#[cfg(feature = "designtime")]
#[derive(Deserialize)]
struct RayCastRequestPayload {
    x: f64,
    y: f64,
    hit_invisible: bool,
}

#[derive(Serialize)]
struct InspectNodeListPayload {
    status: String,
    node_count: Option<usize>,
    nodes_json: Option<String>,
    error: Option<String>,
}

#[cfg(feature = "designtime")]
#[derive(Deserialize)]
struct SelectorQueryRequestPayload {
    selector: String,
}

#[cfg(feature = "designtime")]
#[derive(Deserialize)]
struct ReplaceNodeRequestPayload {
    component_type_id: String,
    template_node_id: usize,
    subtemplate: String,
}

/// Destroy `engine` and clean up the `ManuallyDrop` container surround it.
///
/// The host must retire its wake token before invoking this function.
#[no_mangle]
pub extern "C" fn pax_dealloc_engine(container: *mut PaxEngineContainer) {
    if container.is_null() {
        return;
    }

    unsafe {
        let container = Box::from_raw(container);
        #[cfg(feature = "designtime")]
        container.designtime_manager.borrow_mut().shutdown();
        if !container._engine.is_null() {
            let mut engine = Box::from_raw(container._engine);
            let reason = if engine.runtime_context.application.context().phase()
                == pax_runtime::api::AppPhase::Preparing
            {
                pax_runtime::api::StopReason::PreparationDiscarded
            } else {
                pax_runtime::api::StopReason::HostClosed
            };
            engine.shutdown(reason);
            drop(engine);
        }
        #[cfg(any(target_os = "ios", target_os = "macos"))]
        if !container._render_context.is_null() {
            drop(Box::from_raw(container._render_context));
        }
    }
}

/// Load the template snapshot supplied with a managed Mac development guest.
#[cfg(all(target_os = "macos", feature = "designtime"))]
pub fn preview_manifest(
    initializer: *const std::ffi::c_void,
    embedded: pax_manifest::PaxManifest,
) -> Result<pax_manifest::PaxManifest, String> {
    use std::{ffi::CStr, os::unix::ffi::OsStrExt, path::Path};
    // A Portal process can mount several cartridges. Resolve this initializer's
    // image, since the main application bundle belongs to Portal.
    let mut info = std::mem::MaybeUninit::uninit();
    let image = unsafe {
        if libc::dladdr(initializer, info.as_mut_ptr()) == 0 {
            return Err("Could not locate the native cartridge".into());
        }
        let info = info.assume_init();
        CStr::from_ptr(info.dli_fname)
    };
    let path = Path::new(std::ffi::OsStr::from_bytes(image.to_bytes()));
    let Some(bundle) = path
        .ancestors()
        .find(|p| p.extension().is_some_and(|ext| ext == "app"))
    else {
        return Ok(embedded);
    };
    if !bundle
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name.as_bytes().starts_with(b"pax-guest-"))
    {
        return Ok(embedded);
    }
    let bytes = match std::fs::read(bundle.with_extension("pax-preview.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(embedded),
        Err(e) => return Err(e.to_string()),
    };
    let manifest =
        serde_json::from_slice::<pax_manifest::PaxManifest>(&bytes).map_err(|e| e.to_string())?;
    let identity = pax_designtime::orm::runtime_abi_identity;
    if embedded.main_component_type_id != manifest.main_component_type_id
        || identity(&embedded).map_err(|e| e.to_string())?
            != identity(&manifest).map_err(|e| e.to_string())?
    {
        return Err("Template snapshot needs a different cartridge".into());
    }
    Ok(manifest)
}

/// Connect one independently mounted designtime engine to its guest session.
#[cfg(feature = "designtime")]
#[no_mangle]
pub unsafe extern "C" fn pax_designtime_connect_local_server(
    container: *mut PaxEngineContainer,
    address: *const u8,
    length: usize,
) -> bool {
    let Some(container) = container.as_ref() else {
        return false;
    };
    if address.is_null() || length == 0 || length > 65536 {
        return false;
    }
    let Ok(address) = std::str::from_utf8(std::slice::from_raw_parts(address, length)) else {
        return false;
    };
    container
        .designtime_manager
        .borrow_mut()
        .connect_local_server(address)
        .is_ok()
}

/// Install the cartridge's independent shutdown scheduler before pax_init.
/// This token must outlive the engine and must enqueue onto the UI thread.
#[no_mangle]
pub extern "C" fn pax_set_shutdown_waker(token: u64, wake: extern "C" fn(u64)) {
    pax_runtime::api::application_shutdown::set_shutdown_waker(move || wake(token));
}

/// Advance retired services; no engine pointer or live view is needed.
#[no_mangle]
pub extern "C" fn pax_pump_shutdowns() -> u64 {
    match std::panic::catch_unwind(pax_runtime::api::application_shutdown::pump_shutdowns) {
        Ok(remaining) => remaining as u64,
        Err(_) => {
            log::error!("retired application cleanup panicked");
            1
        }
    }
}

/// Revoke old application authority before activating a replacement cartridge.
#[no_mangle]
pub extern "C" fn pax_shutdown_for_replacement(container: *mut PaxEngineContainer) {
    if container.is_null() {
        return;
    }
    let container = unsafe { &mut *container };
    if !container._engine.is_null() {
        unsafe { &mut *container._engine }.shutdown(pax_runtime::api::StopReason::Replaced);
    }
}

/// Register a host-owned scheduling endpoint from the UI thread. Publishers
/// carry only `token`; the callback must enqueue work on the host's UI queue
/// and validate that token there before resolving an engine.
#[no_mangle]
pub extern "C" fn pax_set_property_waker(
    container: *mut PaxEngineContainer,
    token: u64,
    wake: extern "C" fn(u64),
) {
    if container.is_null() {
        return;
    }
    let container = unsafe { &*container };
    if container._engine.is_null() {
        return;
    }
    let engine = unsafe { &*container._engine };
    engine
        .runtime_context
        .application
        .set_waker(move || wake(token));
}

/// UI-thread recheck for a queued wake that an intervening frame may satisfy.
#[no_mangle]
pub extern "C" fn pax_has_pending_properties(container: *mut PaxEngineContainer) -> bool {
    if container.is_null() {
        return false;
    }
    let container = unsafe { &*container };
    if container._engine.is_null() {
        return false;
    }
    let ctx = &unsafe { &*container._engine }.runtime_context;
    ctx.application.has_pending_work() || ctx.has_deferred_work()
}

/// Starts the irreversible final commit for a preflighted revision.
#[cfg(feature = "designtime")]
#[no_mangle]
pub extern "C" fn pax_designtime_activate_app_revision(
    container: *mut PaxEngineContainer,
    logic_revision_id: *const c_char,
) -> bool {
    if container.is_null() || logic_revision_id.is_null() {
        return false;
    }

    let Ok(logic_revision_id) = unsafe { CStr::from_ptr(logic_revision_id) }.to_str() else {
        return false;
    };
    let container = unsafe { &mut *container };
    container
        .designtime_manager
        .borrow_mut()
        .activate_app_revision(logic_revision_id)
        .unwrap_or_else(|error| {
            eprintln!("failed to activate designtime logic revision {logic_revision_id}: {error}");
            false
        })
}

/// Starts server-side replay and ABI validation without ticking the candidate.
#[cfg(feature = "designtime")]
#[no_mangle]
pub extern "C" fn pax_designtime_request_app_revision_activation(
    container: *mut PaxEngineContainer,
    logic_revision_id: *const c_char,
) -> bool {
    if container.is_null() || logic_revision_id.is_null() {
        return false;
    }

    let Ok(logic_revision_id) = unsafe { CStr::from_ptr(logic_revision_id) }.to_str() else {
        return false;
    };
    let container = unsafe { &mut *container };
    if container._engine.is_null() {
        return false;
    }
    let screenshots = unsafe { &mut *container._engine }
        .runtime_context
        .get_screenshot_map();
    let mut manager = container.designtime_manager.borrow_mut();
    if !manager.prime_app_revision(logic_revision_id) {
        return false;
    }
    manager
        .handle_recv(screenshots)
        .unwrap_or_else(|error| eprintln!("designtime receive failed: {error:?}"));
    manager
        .request_app_revision_activation(logic_revision_id)
        .unwrap_or_else(|error| {
            eprintln!("failed to request designtime logic revision {logic_revision_id}: {error}");
            false
        })
}

/// Polls only the candidate's designtime transport. The numeric values are a
/// stable host ABI: unknown=0, preparing=1, prepared=2, committing=3,
/// committed=4, rejected=5.
#[cfg(feature = "designtime")]
#[no_mangle]
pub extern "C" fn pax_designtime_poll_app_revision_activation(
    container: *mut PaxEngineContainer,
    logic_revision_id: *const c_char,
) -> i32 {
    if container.is_null() || logic_revision_id.is_null() {
        return 0;
    }

    let Ok(logic_revision_id) = unsafe { CStr::from_ptr(logic_revision_id) }.to_str() else {
        return 0;
    };
    let container = unsafe { &mut *container };
    if container._engine.is_null() {
        return 0;
    }
    let screenshots = unsafe { &mut *container._engine }
        .runtime_context
        .get_screenshot_map();
    let mut manager = container.designtime_manager.borrow_mut();
    manager
        .handle_recv(screenshots)
        .unwrap_or_else(|error| eprintln!("designtime receive failed: {error:?}"));
    match manager.app_revision_activation_status(logic_revision_id) {
        AppRevisionActivationStatus::Unknown => 0,
        AppRevisionActivationStatus::Preparing => 1,
        AppRevisionActivationStatus::Prepared => 2,
        AppRevisionActivationStatus::Committing => 3,
        AppRevisionActivationStatus::Committed => 4,
        AppRevisionActivationStatus::Rejected => 5,
    }
}

/// Cancels only a preflight activation; the runtime gate refuses cancellation
/// once the final commit message may have reached the server.
#[cfg(feature = "designtime")]
#[no_mangle]
pub extern "C" fn pax_designtime_cancel_app_revision_activation(
    container: *mut PaxEngineContainer,
    logic_revision_id: *const c_char,
) -> bool {
    if container.is_null() || logic_revision_id.is_null() {
        return false;
    }

    let Ok(logic_revision_id) = unsafe { CStr::from_ptr(logic_revision_id) }.to_str() else {
        return false;
    };
    let container = unsafe { &mut *container };
    container
        .designtime_manager
        .borrow_mut()
        .cancel_app_revision_activation(logic_revision_id)
}

/// Prime a newly initialized designtime cartridge with the revision selected
/// by its host before the strict activation acknowledgement is attempted.
#[cfg(feature = "designtime")]
#[no_mangle]
pub extern "C" fn pax_designtime_prime_app_revision(
    container: *mut PaxEngineContainer,
    logic_revision_id: *const c_char,
) -> bool {
    if container.is_null() || logic_revision_id.is_null() {
        return false;
    }

    let Ok(logic_revision_id) = unsafe { CStr::from_ptr(logic_revision_id) }.to_str() else {
        return false;
    };
    let container = unsafe { &mut *container };
    container
        .designtime_manager
        .borrow_mut()
        .prime_app_revision(logic_revision_id)
}

/// Send `interrupt`s from the chassis, for example: user input
/// Note that in any single-threaded environment, these interrupts will happen
/// synchronously between engine ticks, allowing for safe unwrapping / borrowing
/// of engine and runtime here.
/// Returns whether a keyboard or wheel handler prevented the native default action.
/// Other interrupt kinds currently return false.
#[no_mangle]
pub extern "C" fn pax_interrupt(
    engine_container: *mut PaxEngineContainer,
    buffer: *const InterruptBuffer,
) -> bool {
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let engine = unsafe { Box::from_raw(engine_container._engine) };

    let length: u64 = unsafe { (*buffer).length.try_into().unwrap() };

    let slice = unsafe {
        if (*buffer).data_ptr.is_null() {
            &mut []
        } else {
            std::slice::from_raw_parts((*buffer).data_ptr, length.try_into().unwrap())
        }
    };

    let interrupt_wrapped: Result<NativeInterrupt, DeserializationError> =
        flexbuffers::from_slice(slice);
    let interrupt = interrupt_wrapped.unwrap();
    let mut prevent_default = false;
    match &interrupt {
        NativeInterrupt::MeshLoaded { request, data, error } => {
            engine
                .runtime_context
                .finish_mesh_load(*request, data, error.as_deref());
        }
        NativeInterrupt::Image(args) => match args {
            ImageLoadInterruptArgs::Reference(_ref_args) => {
                #[cfg(any(target_os = "ios", target_os = "macos"))]
                {
                    let ref_args = _ref_args;
                    let render_context = ensure_render_context(&mut engine_container);
                    let identifier = if ref_args.path.is_empty() {
                        format!("image-{}", ref_args.id)
                    } else {
                        ref_args.path.clone()
                    };
                    let image_data = unsafe {
                        std::slice::from_raw_parts(
                            ref_args.image_data as *const u8,
                            ref_args.image_data_length,
                        )
                    };
                    render_context.renderer_mut().load_image(
                        &identifier,
                        image_data,
                        ref_args.width,
                        ref_args.height,
                    );
                    engine.runtime_context.set_all_canvases_dirty();
                    engine.runtime_context.mark_all_canvas_nodes_dirty();
                }
            }
            ImageLoadInterruptArgs::Data(_args) => {}
        },
        NativeInterrupt::Screenshot(args) => match args {
            ImageLoadInterruptArgs::Reference(ref_args) => {
                let ptr = ref_args.image_data as *const u8;
                let data =
                    unsafe { std::slice::from_raw_parts(ptr, ref_args.image_data_length).to_vec() };
                let screenshot_data = ScreenshotData {
                    id: ref_args.id,
                    data,
                    width: ref_args.width,
                    height: ref_args.height,
                };
                engine
                    .runtime_context
                    .load_screenshot(ref_args.id, screenshot_data);
            }
            ImageLoadInterruptArgs::Data(_data_args) => {}
        },
        _ => {
            prevent_default = engine_container
                .interrupt_dispatcher
                .dispatch(&engine, &interrupt)
                .unwrap_or(false);
        }
    }

    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);
    prevent_default
}

/// Perform full tick of engine, including property computation, lifecycle event handling, and rendering side-effects.
/// Returns a message queue of native rendering actions encoded as a Flexbuffer via FFI to Swift.
/// The returned message queue requires explicit deallocation: `pax_deallocate_message_queue`
#[no_mangle] //Exposed to Swift via PaxCartridge.h
pub extern "C" fn pax_tick(
    engine_container: *mut PaxEngineContainer,
    _render_target: *mut c_void,
    width: f32,
    height: f32,
    _dpr: f32,
) -> *mut NativeMessageQueue {
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let mut engine = unsafe { Box::from_raw(engine_container._engine) };

    #[cfg(feature = "designtime")]
    {
        engine_container
            .designtime_manager
            .borrow_mut()
            .handle_recv(engine.runtime_context.get_screenshot_map())
            .unwrap_or_else(|err| eprintln!("designtime receive failed: {err:?}"));
        apply_designtime_userland_reload(
            &mut engine,
            engine_container
                .userland_definition_to_instance_traverser
                .as_ref(),
            &engine_container.designtime_manager,
        );
    }

    engine.set_viewport_size((width as f64, height as f64));
    let messages = engine.tick();

    for message in &messages {
        if let NativeMessage::ScrollerDelete(id) = message {
            engine_container.interrupt_dispatcher.forget_scroller(*id);
        }
    }
    let queue_container = serialize_message_queue(messages);
    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);
    queue_container
}

#[no_mangle]
pub extern "C" fn pax_get_layer_canvas_plan(
    engine_container: *mut PaxEngineContainer,
    layer_id: u32,
    dpr: f32,
) -> *mut NativeMessageQueue {
    if engine_container.is_null() {
        return std::ptr::null_mut();
    }
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let engine = unsafe { Box::from_raw(engine_container._engine) };
    let ctx = &engine.runtime_context;
    let dpr = (dpr as f64).max(1.0);
    let tiling_policy = native_surface_tiling_policy(engine.scroller_tiling_policy, dpr);
    let layer = layer_id as usize;

    let plan = if let Some(owner) = ctx.get_layer_scroller_owner(layer) {
        let scroller_id = owner.to_u32();
        if let Some(state) = ctx.get_scroller_surface_state(scroller_id) {
            let host_signature = format!("scroller:{scroller_id}");
            let mut viewport_width = state.viewport_width;
            let mut viewport_height = state.viewport_height;
            let mut scroll_x = if state.presentation_scroll_x.is_finite() {
                state.presentation_scroll_x
            } else {
                state.scroll_x
            };
            let mut scroll_y = if state.presentation_scroll_y.is_finite() {
                state.presentation_scroll_y
            } else {
                state.scroll_y
            };
            if ctx.get_root_scroller_id() == Some(scroller_id) {
                if let Some(visual) = ctx.get_visual_viewport_state() {
                    viewport_width = visual.width;
                    viewport_height = visual.height;
                    scroll_x = visual.page_scroll_x;
                    scroll_y = visual.page_scroll_y;
                }
            }
            Some(scroller_canvas_plan_with_policy(
                layer,
                host_signature,
                state.content_width,
                state.content_height,
                viewport_width,
                viewport_height,
                scroll_x,
                scroll_y,
                dpr,
                tiling_policy,
            ))
        } else {
            None
        }
    } else if layer == 0 {
        let viewport = ctx.globals().viewport.get();
        let host_signature = "root".to_string();
        let width = viewport.bounds.0;
        let height = viewport.bounds.1;
        Some(scroller_canvas_plan_with_policy(
            layer,
            host_signature,
            width,
            height,
            width,
            height,
            0.0,
            0.0,
            dpr,
            tiling_policy,
        ))
    } else {
        None
    };

    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);

    match plan {
        Some(plan) => serialize_payload(&plan),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn pax_surface_registry_begin_frame(
    engine_container: *mut PaxEngineContainer,
    layer_count: u32,
) {
    if engine_container.is_null() {
        return;
    }
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        let render_context = ensure_render_context(&mut engine_container);
        let registry = render_context.registry();
        registry.borrow_mut().begin_frame(layer_count as usize);
    }
    let _ = Box::into_raw(engine_container);
}

#[no_mangle]
pub extern "C" fn pax_surface_registry_set_layer_active(
    engine_container: *mut PaxEngineContainer,
    layer_id: u32,
    active: bool,
) {
    if engine_container.is_null() {
        return;
    }
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        let render_context = ensure_render_context(&mut engine_container);
        let registry = render_context.registry();
        registry
            .borrow_mut()
            .set_layer_active(layer_id as usize, active);
    }
    let _ = Box::into_raw(engine_container);
}

#[no_mangle]
pub extern "C" fn pax_surface_registry_register_surface(
    engine_container: *mut PaxEngineContainer,
    layer_id: u32,
    key_ptr: *const std::os::raw::c_char,
    host_signature_ptr: *const std::os::raw::c_char,
    origin_x: f32,
    origin_y: f32,
    replay_priority: i32,
    logical_width: f32,
    logical_height: f32,
    surface_width: u32,
    surface_height: u32,
    dpr_x: f32,
    dpr_y: f32,
    layer_ptr: *mut c_void,
) {
    if engine_container.is_null() || key_ptr.is_null() || host_signature_ptr.is_null() {
        return;
    }
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        let key = unsafe { CStr::from_ptr(key_ptr) }
            .to_string_lossy()
            .to_string();
        let host_signature = unsafe { CStr::from_ptr(host_signature_ptr) }
            .to_string_lossy()
            .to_string();
        let render_context = ensure_render_context(&mut engine_container);
        let registry = render_context.registry();
        registry.borrow_mut().register_surface(
            layer_id as usize,
            SurfaceRegistration {
                key,
                host_signature,
                origin_x,
                origin_y,
                replay_priority,
                logical_width,
                logical_height,
                surface_width,
                surface_height,
                dpr: [dpr_x, dpr_y],
                layer_ptr,
            },
        );
    }
    let _ = Box::into_raw(engine_container);
}

#[no_mangle]
pub extern "C" fn pax_refresh_render_surfaces(engine_container: *mut PaxEngineContainer) {
    if engine_container.is_null() {
        return;
    }
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        let render_context = ensure_render_context(&mut engine_container);
        let layer_count = render_context.renderer_mut().layers();
        let layers: Vec<usize> = (0..layer_count).collect();
        render_context.renderer_mut().refresh_layers(&layers);
    }
    let _ = Box::into_raw(engine_container);
}

#[no_mangle]
pub extern "C" fn pax_render(engine_container: *mut PaxEngineContainer) {
    if engine_container.is_null() {
        return;
    }
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let mut engine = unsafe { Box::from_raw(engine_container._engine) };

    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        let render_context = ensure_render_context(&mut engine_container);
        let renderer = render_context.renderer_mut();
        for layer_id in renderer.take_ready_canvas_layers() {
            engine.runtime_context.set_canvas_dirty(layer_id);
            engine
                .runtime_context
                .mark_canvas_nodes_on_layer_dirty(layer_id);
        }
        for update in renderer.take_replay_canvas_layer_updates() {
            engine.runtime_context.request_canvas_replay(update);
        }
        engine.render(renderer as &mut dyn RenderContext);
    }

    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);
}

#[no_mangle]
pub extern "C" fn pax_designtime_inspect_tree(
    engine_container: *mut PaxEngineContainer,
    max_depth: i64,
) -> *mut NativeMessageQueue {
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let engine = unsafe { Box::from_raw(engine_container._engine) };

    let payload = inspect_tree_payload(&engine_container, &engine, max_depth);
    let payload_bytes = serde_json::to_vec(&payload).unwrap_or_else(|err| {
        format!(
            "{{\"status\":\"error\",\"node_count\":null,\"tree_json\":null,\"error\":\"failed to serialize inspect tree payload: {}\"}}",
            err
        )
        .into_bytes()
    });

    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);

    bytes_to_native_message_queue(payload_bytes)
}

#[no_mangle]
pub extern "C" fn pax_designtime_replace_node(
    engine_container: *mut PaxEngineContainer,
    request_buffer: *const InterruptBuffer,
) -> *mut NativeMessageQueue {
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let engine = unsafe { Box::from_raw(engine_container._engine) };

    let payload_bytes = replace_node_payload_bytes(&engine_container, request_buffer);

    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);

    bytes_to_native_message_queue(payload_bytes)
}

#[no_mangle]
pub extern "C" fn pax_designtime_ray_cast(
    engine_container: *mut PaxEngineContainer,
    request_buffer: *const InterruptBuffer,
) -> *mut NativeMessageQueue {
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let engine = unsafe { Box::from_raw(engine_container._engine) };

    let payload_bytes = ray_cast_payload_bytes(&engine_container, &engine, request_buffer);

    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);

    bytes_to_native_message_queue(payload_bytes)
}

#[no_mangle]
pub extern "C" fn pax_designtime_selector_query(
    engine_container: *mut PaxEngineContainer,
    request_buffer: *const InterruptBuffer,
) -> *mut NativeMessageQueue {
    let mut engine_container = unsafe { Box::from_raw(engine_container) };
    let engine = unsafe { Box::from_raw(engine_container._engine) };

    let payload_bytes = selector_query_payload_bytes(&engine_container, &engine, request_buffer);

    engine_container._engine = Box::into_raw(engine);
    let _ = Box::into_raw(engine_container);

    bytes_to_native_message_queue(payload_bytes)
}

/// Read a mounted guest on its owner thread. The query and reply use logical
/// guest coordinates and the portable scene records in `pax_message::scene`.
#[cfg(feature = "designtime")]
#[no_mangle]
pub extern "C" fn pax_designtime_scene(
    container: *mut PaxEngineContainer,
    request: *const InterruptBuffer,
) -> *mut NativeMessageQueue {
    if container.is_null() || request.is_null() {
        return std::ptr::null_mut();
    }
    let container = unsafe { &*container };
    let engine = unsafe { &*container._engine };
    let _graph = engine.runtime_context.property_graph.enter();
    let response = serde_json::from_slice(request_slice(request))
        .map_err(|e| e.to_string())
        .and_then(|query| {
            let revision = container
                .designtime_manager
                .borrow()
                .get_last_rendered_manifest_version()
                .get();
            let manifest = container
                .userland_definition_to_instance_traverser
                .get_manifest();
            let mut snapshot = pax_runtime::designtime_support::scene::inspect_scene(
                engine, &manifest, revision, &query,
            )?;
            snapshot.source_stamp = container.designtime_manager.borrow().authoring_stamp();
            Ok(snapshot)
        });
    bytes_to_native_message_queue(serde_json::to_vec(&response).expect("scene reply serializes"))
}

fn bytes_to_native_message_queue(data_buffer: Vec<u8>) -> *mut NativeMessageQueue {
    let length = data_buffer.len();
    let leaked_data: ManuallyDrop<Box<[u8]>> = ManuallyDrop::new(data_buffer.into_boxed_slice());

    unsafe {
        transmute(Box::new(NativeMessageQueue {
            data_ptr: Box::into_raw(ManuallyDrop::into_inner(leaked_data)),
            length: length as u64,
        }))
    }
}

fn inspect_tree_payload(
    #[allow(unused_variables)] engine_container: &PaxEngineContainer,
    #[allow(unused_variables)] engine: &PaxEngine,
    #[allow(unused_variables)] max_depth: i64,
) -> InspectTreePayload {
    #[cfg(feature = "designtime")]
    {
        let payload = build_designtime_inspect_tree_payload(
            engine,
            engine_container
                .userland_definition_to_instance_traverser
                .as_ref(),
            max_depth,
        );
        return InspectTreePayload {
            status: payload.status,
            node_count: payload.node_count,
            tree_json: payload.tree_json,
            error: payload.error,
        };
    }

    #[cfg(not(feature = "designtime"))]
    {
        let _ = (engine_container, engine, max_depth);
        inspect_tree_error("inspect tree requires a designtime-enabled build")
    }
}

#[cfg(not(feature = "designtime"))]
fn inspect_tree_error(error: impl Into<String>) -> InspectTreePayload {
    InspectTreePayload {
        status: "error".to_string(),
        node_count: None,
        tree_json: None,
        error: Some(error.into()),
    }
}

fn inspect_node_list_error(error: impl Into<String>) -> InspectNodeListPayload {
    InspectNodeListPayload {
        status: "error".to_string(),
        node_count: None,
        nodes_json: None,
        error: Some(error.into()),
    }
}

#[cfg(feature = "designtime")]
fn request_slice<'a>(request_buffer: *const InterruptBuffer) -> &'a [u8] {
    let length: u64 = unsafe { (*request_buffer).length.try_into().unwrap_or_default() };
    unsafe {
        if (*request_buffer).data_ptr.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts((*request_buffer).data_ptr as *const u8, length as usize)
        }
    }
}

fn replace_node_payload_bytes(
    #[allow(unused_variables)] engine_container: &PaxEngineContainer,
    #[allow(unused_variables)] request_buffer: *const InterruptBuffer,
) -> Vec<u8> {
    #[cfg(feature = "designtime")]
    {
        let slice = request_slice(request_buffer);

        let payload = match serde_json::from_slice::<ReplaceNodeRequestPayload>(slice) {
            Ok(payload) => payload,
            Err(error) => {
                return serde_json::to_vec(&serde_json::json!({
                    "status": "error",
                    "component_type_id": "",
                    "template_node_id": 0,
                    "reload_scope": "error",
                    "reloaded_template_node_id": null,
                    "source_path": null,
                    "error": format!("failed to decode replace-node payload: {error}"),
                }))
                .unwrap_or_else(|serialization_error| {
                    format!(
                        "{{\"status\":\"error\",\"component_type_id\":\"\",\"template_node_id\":0,\"reload_scope\":\"error\",\"reloaded_template_node_id\":null,\"source_path\":null,\"error\":\"failed to decode replace-node payload and failed to serialize fallback: {}\"}}",
                        serialization_error
                    )
                    .into_bytes()
                });
            }
        };

        let response_payload = apply_designtime_replace_node_subtemplate(
            engine_container
                .userland_definition_to_instance_traverser
                .as_ref(),
            &engine_container.designtime_manager,
            &payload.component_type_id,
            payload.template_node_id,
            &payload.subtemplate,
        );
        serde_json::to_vec(&response_payload).unwrap_or_else(|error| {
            format!(
                "{{\"status\":\"error\",\"component_type_id\":\"{}\",\"template_node_id\":{},\"reload_scope\":\"error\",\"reloaded_template_node_id\":null,\"source_path\":null,\"error\":\"failed to serialize replace-node payload: {}\"}}",
                payload.component_type_id,
                payload.template_node_id,
                error
            )
            .into_bytes()
        })
    }

    #[cfg(not(feature = "designtime"))]
    {
        let _ = (engine_container, request_buffer);
        serde_json::to_vec(&serde_json::json!({
            "status": "error",
            "component_type_id": "",
            "template_node_id": 0,
            "reload_scope": "error",
            "reloaded_template_node_id": null,
            "source_path": null,
            "error": "replace-node requires a designtime-enabled build",
        }))
        .unwrap()
    }
}

fn ray_cast_payload_bytes(
    #[allow(unused_variables)] engine_container: &PaxEngineContainer,
    #[allow(unused_variables)] engine: &PaxEngine,
    #[allow(unused_variables)] request_buffer: *const InterruptBuffer,
) -> Vec<u8> {
    #[cfg(feature = "designtime")]
    {
        let slice = request_slice(request_buffer);
        let payload = match serde_json::from_slice::<RayCastRequestPayload>(slice) {
            Ok(payload) => payload,
            Err(error) => {
                return serde_json::to_vec(&inspect_node_list_error(format!(
                    "failed to decode ray-cast payload: {error}"
                )))
                .unwrap();
            }
        };

        let payload = build_designtime_ray_cast_payload(
            engine,
            engine_container
                .userland_definition_to_instance_traverser
                .as_ref(),
            payload.x,
            payload.y,
            payload.hit_invisible,
        );
        serde_json::to_vec(&InspectNodeListPayload {
            status: payload.status,
            node_count: payload.node_count,
            nodes_json: payload.nodes_json,
            error: payload.error,
        })
        .unwrap_or_else(|error| {
            serde_json::to_vec(&inspect_node_list_error(format!(
                "failed to serialize ray-cast payload: {error}"
            )))
            .unwrap()
        })
    }

    #[cfg(not(feature = "designtime"))]
    {
        let _ = (engine_container, engine, request_buffer);
        serde_json::to_vec(&inspect_node_list_error(
            "ray-cast requires a designtime-enabled build",
        ))
        .unwrap()
    }
}

fn selector_query_payload_bytes(
    #[allow(unused_variables)] engine_container: &PaxEngineContainer,
    #[allow(unused_variables)] engine: &PaxEngine,
    #[allow(unused_variables)] request_buffer: *const InterruptBuffer,
) -> Vec<u8> {
    #[cfg(feature = "designtime")]
    {
        let slice = request_slice(request_buffer);
        let payload = match serde_json::from_slice::<SelectorQueryRequestPayload>(slice) {
            Ok(payload) => payload,
            Err(error) => {
                return serde_json::to_vec(&inspect_node_list_error(format!(
                    "failed to decode selector payload: {error}"
                )))
                .unwrap();
            }
        };

        let payload = build_designtime_selector_query_payload(
            engine,
            engine_container
                .userland_definition_to_instance_traverser
                .as_ref(),
            &payload.selector,
        );
        serde_json::to_vec(&InspectNodeListPayload {
            status: payload.status,
            node_count: payload.node_count,
            nodes_json: payload.nodes_json,
            error: payload.error,
        })
        .unwrap_or_else(|error| {
            serde_json::to_vec(&inspect_node_list_error(format!(
                "failed to serialize selector payload: {error}"
            )))
            .unwrap()
        })
    }

    #[cfg(not(feature = "designtime"))]
    {
        let _ = (engine_container, engine, request_buffer);
        serde_json::to_vec(&inspect_node_list_error(
            "selector requires a designtime-enabled build",
        ))
        .unwrap()
    }
}

/// Required manual cleanup callback from Swift after reading a frame's message queue.
/// If this is not called after `pax_tick` is invoked, we will have a memory leak.
#[no_mangle] //Exposed to Swift via PaxCartridge.h
pub extern "C" fn pax_dealloc_message_queue(queue: *mut NativeMessageQueue) {
    unsafe {
        let queue_container = Box::from_raw(queue);
        let data_buffer = Box::from_raw(queue_container.data_ptr);
        drop(data_buffer);
        drop(queue_container);
    }
}

/// Copy a bounded request into the application's UI queue. The reply buffer is
/// borrowed only during the callback; the host must copy it before returning.
/// Every accepted call replies once, including cancellation. Host callbacks must
/// defer user code so it cannot reenter an engine during delivery or teardown.
///
/// # Safety
/// `container` is a live engine on its UI owner. `data` addresses `len` readable
/// bytes (or is null for zero bytes); `reply` and `context` remain valid until
/// the one reply. Status zero is success; nonzero carries a UTF-8 error.
#[no_mangle]
pub unsafe extern "C" fn pax_cartridge_request(
    container: *mut PaxEngineContainer,
    data: *const u8,
    len: usize,
    context: *mut std::ffi::c_void,
    reply: extern "C" fn(*mut std::ffi::c_void, u32, *const u8, usize),
) {
    let respond = move |result: Result<Vec<u8>, String>| {
        let (status, bytes) = match result {
            Ok(bytes) => (0, bytes),
            Err(error) => (1, error.into_bytes()),
        };
        reply(context, status, bytes.as_ptr(), bytes.len());
    };
    if container.is_null()
        || len > pax_runtime::api::HOST_MESSAGE_LIMIT
        || (len != 0 && data.is_null())
    {
        respond(Err("invalid host request".into()));
        return;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let engine = unsafe { &*(*container)._engine };
        let bytes = if len == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }.to_vec()
        };
        engine
            .runtime_context
            .application
            .context()
            .request(bytes, respond);
    }));
    // A panic in a foreign callback is not recoverable. Rust callback panics are
    // already converted to errors inside the application's request dispatcher.
    if result.is_err() {
        std::process::abort();
    }
}

/// Activate a successfully mounted application after host/revision commitment.
#[no_mangle]
pub extern "C" fn pax_activate_application(container: *mut PaxEngineContainer) {
    if container.is_null() {
        return;
    }
    let container = unsafe { &*container };
    if container._engine.is_null() {
        return;
    }
    // Never allow a hook panic to cross the C ABI.
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        unsafe { &*container._engine }.activate_application();
    }))
    .is_err()
    {
        eprintln!("application activation panicked");
        unsafe { &mut *container._engine }.shutdown(pax_runtime::api::StopReason::HostClosed);
    }
}
